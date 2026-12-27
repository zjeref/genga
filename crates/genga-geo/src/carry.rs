//! Building new meshes out of old ones without losing attributes: every new vertex, corner, edge and
//! face says which old elements it comes from, [`Build::finish`] does the rest.

use genga_core::*;
use rayon::prelude::*;
use std::collections::HashMap;

pub(crate) const NONE: u32 = u32::MAX;
const MIXED: u32 = 1 << 31;

/// Values that can be mixed. `items` holds (value, weight); weights add up to about 1.
pub(crate) trait Blend: Copy + Default + Send + Sync {
    fn blend(items: impl Iterator<Item = (Self, f32)>) -> Self;
}
macro_rules! blend_sum {
    ($($t:ty),*) => {$(impl Blend for $t {
        fn blend(items: impl Iterator<Item = (Self, f32)>) -> Self {
            items.fold(Self::default(), |a, (v, w)| a + v * w)
        }
    })*};
}
blend_sum!(f32, Vec2, Vec3);
impl Blend for [f32; 4] {
    fn blend(items: impl Iterator<Item = (Self, f32)>) -> Self {
        items.fold([0.0; 4], |a, (v, w)| std::array::from_fn(|i| a[i] + v[i] * w))
    }
}
/// Whole numbers and flags do not mix: the heaviest source wins.
macro_rules! blend_max {
    ($($t:ty),*) => {$(impl Blend for $t {
        fn blend(items: impl Iterator<Item = (Self, f32)>) -> Self {
            items.fold((Self::default(), f32::NEG_INFINITY), |a, b| if b.1 > a.1 { b } else { a }).0
        }
    })*};
}
blend_max!(i32, u32, u8);

/// Where new elements come from: one old element, a weighted mix, or nothing.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sources {
    at: Vec<u32>,
    ends: Vec<u32>,
    mix: Vec<(u32, f32)>,
}
impl Sources {
    pub fn from_ids(at: Vec<u32>) -> Self {
        Sources { at, ends: vec![], mix: vec![] }
    }
    pub fn with_capacity(n: usize) -> Self {
        Sources { at: Vec::with_capacity(n), ends: vec![], mix: vec![] }
    }
    pub fn len(&self) -> usize {
        self.at.len()
    }
    /// `from` may be `NONE`.
    pub fn one(&mut self, from: u32) {
        self.at.push(from);
    }
    pub fn mix(&mut self, items: &[(u32, f32)]) {
        match items {
            [] => self.at.push(NONE),
            [(i, _)] => self.at.push(*i),
            _ => {
                self.at.push(MIXED | self.ends.len() as u32);
                self.mix.extend_from_slice(items);
                self.ends.push(self.mix.len() as u32);
            }
        }
    }
    pub fn row(&self, i: usize) -> impl Iterator<Item = (u32, f32)> + '_ {
        let a = self.at[i];
        let (one, many): (Option<(u32, f32)>, &[(u32, f32)]) = if a == NONE {
            (None, &[])
        } else if a & MIXED == 0 {
            (Some((a, 1.0)), &[])
        } else {
            let k = (a & !MIXED) as usize;
            (None, &self.mix[if k == 0 { 0 } else { self.ends[k - 1] as usize }..self.ends[k] as usize])
        };
        one.into_iter().chain(many.iter().copied())
    }
    pub fn gather<T: Blend>(&self, data: &[T]) -> Vec<T> {
        if data.is_empty() {
            return vec![];
        }
        self.at
            .par_iter()
            .enumerate()
            .with_min_len(4096)
            .map(|(i, a)| match *a {
                NONE => T::default(),
                a if a & MIXED == 0 => data[a as usize],
                _ => T::blend(self.row(i).map(|(s, w)| (data[s as usize], w))),
            })
            .collect()
    }
    fn gather_buf<T: Blend>(&self, data: &Buf<T>) -> Buf<T> {
        self.gather(data).into()
    }
    pub fn deform(&self, d: &Deform) -> Deform {
        if d.is_empty() {
            return Deform::default();
        }
        let rows: Vec<Vec<VertWeight>> = (0..self.len())
            .into_par_iter()
            .with_min_len(1024)
            .map(|i| {
                let mut out: Vec<VertWeight> = vec![];
                for (s, w) in self.row(i) {
                    for x in d.of(s as usize) {
                        match out.iter_mut().find(|o| o.group == x.group) {
                            Some(o) => o.weight += x.weight * w,
                            None => out.push(VertWeight { group: x.group, weight: x.weight * w }),
                        }
                    }
                }
                out
            })
            .collect();
        Deform::from_rows(&rows)
    }
}

/// Take per-element data by index; `NONE` gives the default.
pub(crate) fn pick<T: Copy + Default + Send + Sync>(data: &Buf<T>, from: &[u32]) -> Buf<T> {
    if data.is_empty() {
        return Buf::new();
    }
    from.par_iter().with_min_len(8192).map(|&i| if i == NONE { T::default() } else { data[i as usize] }).collect::<Vec<T>>().into()
}

/// From this vertex and corner on, directions taken from the source are multiplied by these.
#[derive(Clone, Copy)]
struct Turn {
    vert: usize,
    corner: usize,
    /// for shape key offsets
    offsets: Mat3,
    /// for custom normals; zero = compute new ones
    normals: Mat3,
}

/// A mesh under construction.
pub(crate) struct Build<'a> {
    pub src: &'a Mesh,
    pub pos: Vec<Vec3>,
    pub verts: Sources,
    pub offsets: Vec<u32>,
    pub corner_verts: Vec<u32>,
    pub corners: Sources,
    /// per corner: the old edge whose flags the edge to the next corner takes, or `NONE`
    pub corner_edge: Vec<u32>,
    /// per face: old face
    pub faces: Vec<u32>,
    /// edges to list first, with their old edge: loose ones, or all when the order matters
    pub edges: Vec<([u32; 2], u32)>,
    turns: Vec<Turn>,
}

impl<'a> Build<'a> {
    pub fn new(src: &'a Mesh) -> Self {
        Self::with_capacity(src, 0, 0, 0)
    }
    pub fn with_capacity(src: &'a Mesh, verts: usize, faces: usize, corners: usize) -> Self {
        let mut offsets = Vec::with_capacity(faces + 1);
        offsets.push(0);
        Build {
            src,
            pos: Vec::with_capacity(verts),
            verts: Sources::with_capacity(verts),
            offsets,
            corner_verts: Vec::with_capacity(corners),
            corners: Sources::with_capacity(corners),
            corner_edge: Vec::with_capacity(corners),
            faces: Vec::with_capacity(faces),
            edges: vec![],
            turns: vec![],
        }
    }
    pub fn vert(&mut self, p: Vec3, from: u32) -> u32 {
        self.pos.push(p);
        self.verts.one(from);
        self.pos.len() as u32 - 1
    }
    pub fn vert_mix(&mut self, p: Vec3, from: &[(u32, f32)]) -> u32 {
        self.pos.push(p);
        self.verts.mix(from);
        self.pos.len() as u32 - 1
    }
    pub fn corner(&mut self, vert: u32, from: u32, edge: u32) {
        self.corner_verts.push(vert);
        self.corners.one(from);
        self.corner_edge.push(edge);
    }
    pub fn corner_mix(&mut self, vert: u32, from: &[(u32, f32)], edge: u32) {
        self.corner_verts.push(vert);
        self.corners.mix(from);
        self.corner_edge.push(edge);
    }
    /// Close the face made of the corners added since the last one. A face that has collapsed to
    /// fewer than three different vertices is dropped; returns whether it was kept.
    pub fn end_face(&mut self, from: u32) -> bool {
        let s = *self.offsets.last().unwrap() as usize;
        let v = &self.corner_verts[s..];
        let n = v.len();
        if n < 3 || (n == 3 && (v[0] == v[1] || v[1] == v[2] || v[2] == v[0])) || (0..n).any(|i| v[i] == v[(i + 1) % n]) {
            // rebuild without repeated neighbours
            let keep: Vec<usize> = (0..n).filter(|&i| v[i] != v[(i + 1) % n]).collect();
            let old: Vec<(u32, Vec<(u32, f32)>, u32)> = keep.iter().map(|&i| (v[i], self.corners.row(s + i).collect(), self.corner_edge[s + i])).collect();
            self.corner_verts.truncate(s);
            self.corner_edge.truncate(s);
            self.corners.at.truncate(s);
            let mut distinct: Vec<u32> = old.iter().map(|o| o.0).collect();
            distinct.sort_unstable();
            distinct.dedup();
            if distinct.len() < 3 {
                return false;
            }
            for (v, c, e) in old {
                self.corner_mix(v, &c, e);
            }
        }
        self.offsets.push(self.corner_verts.len() as u32);
        self.faces.push(from);
        true
    }
    /// Copy every vertex, edge and face of the source through `f`; `flip` reverses the faces.
    /// Returns the index of the first new vertex.
    pub fn copy_all(&mut self, turn: Mat3, flip: bool, f: impl Fn(Vec3) -> Vec3) -> u32 {
        let (m, base) = (self.src, self.pos.len() as u32);
        self.turn(turn);
        self.pos.extend(m.positions.iter().map(|p| f(*p)));
        self.verts.at.extend(0..m.vert_count() as u32);
        self.edges.extend(m.edges.iter().enumerate().map(|(i, e)| (e.map(|v| v + base), i as u32)));
        for i in 0..m.face_count() {
            self.copy_face(i, base, flip);
        }
        base
    }
    /// Copy a face whose vertices were copied in order starting at `base`.
    pub fn copy_face(&mut self, face: usize, base: u32, flip: bool) {
        let (m, r) = (self.src, self.src.face_range(face));
        if flip {
            for c in r.clone().rev() {
                self.corner(m.corner_verts[c] + base, c as u32, m.corner_edges[if c == r.start { r.end - 1 } else { c - 1 }]);
            }
        } else {
            self.corner_verts.extend(m.corner_verts[r.clone()].iter().map(|v| v + base));
            self.corners.at.extend(r.start as u32..r.end as u32);
            self.corner_edge.extend_from_slice(&m.corner_edges[r]);
        }
        self.offsets.push(self.corner_verts.len() as u32);
        self.faces.push(face as u32);
    }
    /// What is added from now on is moved by `m`: turn its custom normals and shape key offsets.
    pub fn turn(&mut self, m: Mat3) {
        let n = m.inverse().transpose();
        self.turns.push(Turn { vert: self.pos.len(), corner: self.corner_verts.len(), offsets: m, normals: if n.is_finite() { n } else { Mat3::ZERO } });
    }
    /// The same for custom normals only; `Mat3::ZERO` means that no old normal fits.
    pub fn turn_normals(&mut self, normals: Mat3) {
        let offsets = self.turns.last().map_or(Mat3::IDENTITY, |t| t.offsets);
        self.turns.push(Turn { vert: self.pos.len(), corner: self.corner_verts.len(), offsets, normals });
    }

    /// Replace vertices by others (`to[v]`, chains allowed) and drop the unused ones. The order of
    /// what stays does not change. Faces that collapse or double disappear.
    pub fn merge(&mut self, to: &[u32]) {
        let root = |mut v: u32| {
            while to[v as usize] != v {
                v = to[v as usize];
            }
            v
        };
        let mut new = vec![NONE; self.pos.len()];
        let mut keep = vec![];
        for v in 0..self.pos.len() as u32 {
            if root(v) == v {
                new[v as usize] = keep.len() as u32;
                keep.push(v);
            }
        }
        let map: Vec<u32> = (0..self.pos.len() as u32).map(|v| new[root(v) as usize]).collect();
        // vertices that took part, on either side: only their faces can double
        let mut joined = vec![false; self.pos.len()];
        for v in 0..self.pos.len() as u32 {
            if to[v as usize] != v {
                joined[v as usize] = true;
                joined[root(v) as usize] = true;
            }
        }
        self.pos = keep.iter().map(|v| self.pos[*v as usize]).collect();
        self.verts.at = keep.iter().map(|v| self.verts.at[*v as usize]).collect();
        for t in &mut self.turns {
            t.vert = keep.partition_point(|v| (*v as usize) < t.vert);
        }
        self.edges.iter_mut().for_each(|(e, _)| *e = e.map(|v| map[v as usize]));
        self.edges.retain(|(e, _)| e[0] != e[1]);
        let old = std::mem::replace(self, Build::new(self.src));
        self.pos = old.pos;
        self.verts = old.verts;
        self.edges = old.edges;
        self.corners.ends = old.corners.ends;
        self.corners.mix = old.corners.mix;
        let mut seen: HashMap<Vec<u32>, ()> = HashMap::new();
        let mut turns = old.turns.into_iter().peekable();
        for f in 0..old.faces.len() {
            let r = old.offsets[f] as usize..old.offsets[f + 1] as usize;
            while let Some(t) = turns.next_if(|t| t.corner <= r.start) {
                self.turns.push(Turn { corner: self.corner_verts.len(), ..t });
            }
            let v: Vec<u32> = old.corner_verts[r.clone()].iter().map(|v| map[*v as usize]).collect();
            if r.clone().any(|c| to[old.corner_verts[c] as usize] != old.corner_verts[c]) || r.clone().all(|c| joined[old.corner_verts[c] as usize]) {
                // a vertex used twice would make a face that touches itself
                let mut key = v.clone();
                key.sort_unstable();
                key.dedup();
                let collapsed = (0..v.len()).filter(|i| v[*i] != v[(i + 1) % v.len()]).count();
                if key.len() < 3 || key.len() < collapsed || seen.insert(key, ()).is_some() {
                    continue;
                }
            }
            for (i, c) in r.enumerate() {
                self.corner_verts.push(v[i]);
                self.corners.at.push(old.corners.at[c]);
                self.corner_edge.push(old.corner_edge[c]);
            }
            self.end_face(old.faces[f]);
        }
        let end = self.corner_verts.len();
        self.turns.extend(turns.map(|t| Turn { corner: end, ..t }));
    }

    pub fn finish(self) -> Mesh {
        self.finish_with(|_| {})
    }
    /// `extra` may change the mesh at the end.
    pub fn finish_with(self, extra: impl FnOnce(&mut Mesh)) -> Mesh {
        let first: Vec<[u32; 2]> = self.edges.iter().map(|e| e.0).collect();
        let (edges, corner_edges, listed) = derive_edges(self.pos.len(), &self.offsets, &self.corner_verts, &first);
        let mut edge_from = vec![NONE; edges.len()];
        for (i, e) in listed.iter().enumerate() {
            if edge_from[*e as usize] == NONE {
                edge_from[*e as usize] = self.edges[i].1;
            }
        }
        for (c, e) in corner_edges.iter().enumerate() {
            let from = self.corner_edge[c];
            if from != NONE && edge_from[*e as usize] == NONE {
                edge_from[*e as usize] = from;
            }
        }
        let mut m = self.assemble(edges, corner_edges, edge_from);
        extra(&mut m);
        m
    }
    /// The last step, for callers that know the edges already: `edge_from` holds the old edge of
    /// each. `corner_edge` and `edges` are not looked at.
    pub fn assemble(self, edges: Vec<[u32; 2]>, corner_edges: Vec<u32>, edge_from: Vec<u32>) -> Mesh {
        let src = self.src;
        let turned = |mut data: Vec<Vec3>, key: fn(&Turn) -> (usize, Mat3)| {
            for (i, t) in self.turns.iter().enumerate() {
                let (start, m) = key(t);
                if m != Mat3::IDENTITY {
                    let end = self.turns.get(i + 1).map_or(data.len(), |t| key(t).0);
                    data[start..end].iter_mut().for_each(|v| *v = m * *v);
                }
            }
            data
        };
        let attributes = src
            .attributes
            .iter()
            .map(|a| {
                let gather = |d: &AttributeData| {
                    let rows = match a.domain {
                        Domain::Point => &self.verts,
                        Domain::Corner => &self.corners,
                        Domain::Edge => &Sources::from_ids(edge_from.clone()),
                        Domain::Face => &Sources::from_ids(self.faces.clone()),
                    };
                    match d {
                        AttributeData::Float(b) => AttributeData::Float(rows.gather_buf(b)),
                        AttributeData::Int(b) => AttributeData::Int(rows.gather_buf(b)),
                        AttributeData::Vector(b) => AttributeData::Vector(rows.gather_buf(b)),
                        AttributeData::Color(b) => AttributeData::Color(rows.gather_buf(b)),
                    }
                };
                Attribute { name: a.name.clone(), domain: a.domain, data: gather(&a.data) }
            })
            .collect();
        let shape_keys = match src.shape_keys.first() {
            None => vec![],
            Some(basis) if basis.positions.len() != src.vert_count() => vec![],
            Some(basis) => src
                .shape_keys
                .iter()
                .filter(|k| k.positions.len() == src.vert_count())
                .map(|k| {
                    let offset: Vec<Vec3> = k.positions.iter().zip(&basis.positions).map(|(a, b)| a - b).collect();
                    let offset = turned(self.verts.gather(&offset), |t| (t.vert, t.offsets));
                    ShapeKey { name: k.name.clone(), positions: self.pos.iter().zip(offset).map(|(p, o)| *p + o).collect() }
                })
                .collect(),
        };
        let mut m = Mesh {
            primitive: None,
            face_material: pick(&src.face_material, &self.faces),
            face_smooth: pick(&src.face_smooth, &self.faces),
            edge_sharp: pick(&src.edge_sharp, &edge_from),
            edge_seam: pick(&src.edge_seam, &edge_from),
            edge_crease: pick(&src.edge_crease, &edge_from),
            edge_bevel_weight: pick(&src.edge_bevel_weight, &edge_from),
            corner_normals: Buf::new(),
            uv_maps: src.uv_maps.iter().map(|u| UvMap { name: u.name.clone(), data: self.corners.gather_buf(&u.data) }).collect(),
            active_uv: src.active_uv,
            colors: src.colors.iter().map(|c| ColorAttribute { name: c.name.clone(), domain: c.domain, data: if c.domain == Domain::Corner { &self.corners } else { &self.verts }.gather_buf(&c.data) }).collect(),
            active_color: src.active_color,
            vertex_groups: src.vertex_groups.clone(),
            deform: self.verts.deform(&src.deform),
            shape_keys,
            attributes,
            materials: src.materials.clone(),
            corner_edges: corner_edges.into(),
            edges: edges.into(),
            face_offsets: if self.offsets.len() < 2 { Buf::new() } else { self.offsets.into() },
            corner_verts: self.corner_verts.into(),
            positions: self.pos.into(),
            ..Default::default()
        };
        if !src.corner_normals.is_empty() && m.corner_count() > 0 {
            let mut n = turned(self.corners.gather(&src.corner_normals), |t| (t.corner, t.normals));
            // corners without a source get what the finished shape says
            if n.iter().any(|n| n.length_squared() < 1e-6) {
                let made = corner_normals(&m);
                n.iter_mut().zip(made).filter(|(n, _)| n.length_squared() < 1e-6).for_each(|(n, a)| *n = a);
            }
            n.par_iter_mut().with_min_len(4096).for_each(|n| *n = n.normalize_or(Vec3::Z));
            m.corner_normals = n.into();
        }
        m
    }
}

/// Edges of a set of faces: those in `first` come first, the others in order of appearance.
/// Returns the edges, the edge of every corner, and where each of `first` ended up.
pub(crate) fn derive_edges(verts: usize, offsets: &[u32], corner_verts: &[u32], first: &[[u32; 2]]) -> (Vec<[u32; 2]>, Vec<u32>, Vec<u32>) {
    // linked lists per lower vertex; the rare vertex with a long list spills into a hash map
    const LONG: u8 = 24;
    let mut head = vec![NONE; verts];
    let mut count = vec![0u8; verts];
    let mut next: Vec<u32> = Vec::with_capacity(corner_verts.len() / 2 + first.len());
    let mut edges: Vec<[u32; 2]> = Vec::with_capacity(corner_verts.len() / 2 + first.len());
    let mut spill: HashMap<u64, u32> = HashMap::new();
    let mut find = |a: u32, b: u32| -> u32 {
        let (lo, hi) = (a.min(b), a.max(b));
        let mut e = head[lo as usize];
        while e != NONE {
            let x = edges[e as usize];
            if x[0].max(x[1]) == hi {
                return e;
            }
            e = next[e as usize];
        }
        let new = edges.len() as u32;
        if count[lo as usize] >= LONG {
            let e = *spill.entry((lo as u64) << 32 | hi as u64).or_insert(new);
            if e != new {
                return e;
            }
            next.push(NONE);
        } else {
            count[lo as usize] += 1;
            next.push(head[lo as usize]);
            head[lo as usize] = new;
        }
        edges.push([a, b]);
        new
    };
    let listed = first.iter().map(|e| find(e[0], e[1])).collect();
    let mut corner_edges = vec![0u32; corner_verts.len()];
    for w in offsets.windows(2) {
        let (s, e) = (w[0] as usize, w[1] as usize);
        for c in s..e {
            corner_edges[c] = find(corner_verts[c], corner_verts[if c + 1 == e { s } else { c + 1 }]);
        }
    }
    (edges, corner_edges, listed)
}

/// Lists of numbers per element, in one array.
#[derive(Clone, Debug, Default)]
pub(crate) struct Rows {
    pub offsets: Vec<u32>,
    pub items: Vec<u32>,
}
impl Rows {
    /// `pairs` is walked twice: (row, item).
    pub fn new<I: Iterator<Item = (u32, u32)>>(rows: usize, pairs: impl Fn() -> I) -> Rows {
        let mut offsets = vec![0u32; rows + 1];
        for (r, _) in pairs() {
            offsets[r as usize + 1] += 1;
        }
        for i in 0..rows {
            offsets[i + 1] += offsets[i];
        }
        let mut at = offsets.clone();
        let mut items = vec![0u32; offsets[rows] as usize];
        for (r, i) in pairs() {
            items[at[r as usize] as usize] = i;
            at[r as usize] += 1;
        }
        Rows { offsets, items }
    }
    pub fn of(&self, row: usize) -> &[u32] {
        &self.items[self.offsets[row] as usize..self.offsets[row + 1] as usize]
    }
}
/// Corners that run along each edge (one per face that uses it).
pub(crate) fn edge_corners(m: &Mesh) -> Rows {
    Rows::new(m.edge_count(), || m.corner_edges.iter().enumerate().map(|(c, e)| (*e, c as u32)))
}
/// Corners at each vertex.
pub(crate) fn vert_corners(m: &Mesh) -> Rows {
    Rows::new(m.vert_count(), || m.corner_verts.iter().enumerate().map(|(c, v)| (*v, c as u32)))
}
/// Edges at each vertex.
pub(crate) fn vert_edges(m: &Mesh) -> Rows {
    Rows::new(m.vert_count(), || m.edges.iter().enumerate().flat_map(|(i, e)| [(e[0], i as u32), (e[1], i as u32)]))
}
pub(crate) fn corner_faces(m: &Mesh) -> Vec<u32> {
    let mut out = vec![0; m.corner_count()];
    for f in 0..m.face_count() {
        out[m.face_range(f)].fill(f as u32);
    }
    out
}
pub(crate) fn next_corner(m: &Mesh, face: u32, c: u32) -> u32 {
    if c + 1 == m.face_offsets[face as usize + 1] { m.face_offsets[face as usize] } else { c + 1 }
}
pub(crate) fn prev_corner(m: &Mesh, face: u32, c: u32) -> u32 {
    if c == m.face_offsets[face as usize] { m.face_offsets[face as usize + 1] - 1 } else { c - 1 }
}

/// Union-find.
pub(crate) struct Sets(Vec<u32>);
impl Sets {
    pub fn new(n: usize) -> Self {
        Sets((0..n as u32).collect())
    }
    pub fn find(&mut self, mut i: u32) -> u32 {
        while self.0[i as usize] != i {
            self.0[i as usize] = self.0[self.0[i as usize] as usize];
            i = self.0[i as usize];
        }
        i
    }
    /// The lower index becomes the representative.
    pub fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b) as usize] = a.min(b);
        }
    }
}

/// For maps with small whole numbers as keys; several times faster than the standard hash.
#[derive(Clone, Copy, Default)]
pub(crate) struct QuickHasher(u64);
impl std::hash::Hasher for QuickHasher {
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 29
    }
    fn write(&mut self, bytes: &[u8]) {
        bytes.chunks(4).for_each(|c| self.write_u32(c.iter().fold(0, |a, b| a << 8 | *b as u32)));
    }
    fn write_u32(&mut self, x: u32) {
        self.0 = (self.0.rotate_left(23) ^ x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    fn write_i32(&mut self, x: i32) {
        self.write_u32(x as u32);
    }
    fn write_usize(&mut self, x: usize) {
        self.write_u32(x as u32);
    }
}
pub(crate) type QuickMap<K, V> = std::collections::HashMap<K, V, std::hash::BuildHasherDefault<QuickHasher>>;

/// Weight of every vertex in a named group; `None` when the group does not exist (= no restriction).
pub(crate) fn group_weights(m: &Mesh, name: &str) -> Option<Vec<f32>> {
    if name.is_empty() {
        return None;
    }
    let g = m.vertex_groups.iter().position(|n| n == name)? as u32;
    Some((0..m.vert_count()).into_par_iter().with_min_len(4096).map(|v| m.deform.weight(v, g)).collect())
}

/// Mean value coordinates of `p` in a polygon (projected along its normal).
pub(crate) fn polygon_weights(poly: &[Vec3], p: Vec3, out: &mut Vec<f32>) {
    out.clear();
    let n = poly.len();
    let normal = (0..n).fold(Vec3::ZERO, |a, i| a + (poly[i] - p).cross(poly[(i + 1) % n] - p)).normalize_or(Vec3::Z);
    let d: Vec<Vec3> = poly.iter().map(|q| { let d = *q - p; d - normal * d.dot(normal) }).collect();
    let len: Vec<f32> = d.iter().map(|d| d.length()).collect();
    let size = len.iter().fold(0.0f32, |a, b| a.max(*b)).max(1e-30);
    if let Some(i) = len.iter().position(|l| *l < size * 1e-6) {
        out.extend((0..n).map(|k| (k == i) as u32 as f32));
        return;
    }
    // tan(angle / 2) between neighbours, seen from p
    let mut t = vec![0.0f32; n];
    for i in 0..n {
        let j = (i + 1) % n;
        let (cross, dot) = (d[i].cross(d[j]).dot(normal), d[i].dot(d[j]));
        if cross.abs() < 1e-6 * len[i] * len[j] && dot < 0.0 {
            // on this side
            let s = len[i] / (len[i] + len[j]);
            out.extend((0..n).map(|k| if k == i { 1.0 - s } else if k == j { s } else { 0.0 }));
            return;
        }
        t[i] = if cross == 0.0 { 0.0 } else { (len[i] * len[j] - dot) / cross };
    }
    out.extend((0..n).map(|i| (t[(i + n - 1) % n] + t[i]) / len[i]));
    let sum: f32 = out.iter().sum();
    if sum.abs() < 1e-20 || !sum.is_finite() {
        out.iter_mut().for_each(|w| *w = 1.0 / n as f32);
    } else {
        out.iter_mut().for_each(|w| *w /= sum);
    }
}

/// Add rows of (index, weight), joining equal indices.
pub(crate) fn add_mix(out: &mut Vec<(u32, f32)>, items: &[(u32, f32)], factor: f32) {
    if factor == 0.0 {
        return;
    }
    for (i, w) in items {
        match out.iter_mut().find(|o| o.0 == *i) {
            Some(o) => o.1 += w * factor,
            None => out.push((*i, w * factor)),
        }
    }
}

/// Put several meshes into one. Attributes are matched by name, material slots by material.
pub(crate) fn join(parts: &[(&Mesh, Affine3A)]) -> Mesh {
    let Some((first, rest)) = parts.split_first() else { return Mesh::default() };
    let mut out = transformed(first.0, &first.1);
    for (m, t) in rest {
        append(&mut out, &transformed(m, t));
    }
    out
}

/// The mesh moved by a matrix; mirrored matrices flip the faces so that they still point outwards.
pub fn transformed(m: &Mesh, t: &Affine3A) -> Mesh {
    if *t == Affine3A::IDENTITY {
        return Mesh { primitive: None, ..m.clone() };
    }
    let flip = t.matrix3.determinant() < 0.0;
    let mut out = if flip {
        let mut b = Build::with_capacity(m, m.vert_count(), m.face_count(), m.corner_count());
        b.copy_all(Mat3::IDENTITY, true, |p| p);
        b.finish()
    } else {
        Mesh { primitive: None, ..m.clone() }
    };
    let go = |b: &Buf<Vec3>| -> Buf<Vec3> { b.par_iter().with_min_len(8192).map(|p| t.transform_point3(*p)).collect::<Vec<_>>().into() };
    out.positions = go(&out.positions);
    for k in &mut out.shape_keys {
        k.positions = go(&k.positions);
    }
    if !out.corner_normals.is_empty() {
        let n = Mat3::from(t.matrix3).inverse().transpose();
        out.corner_normals = out.corner_normals.iter().map(|x| (n * *x).normalize_or(Vec3::Z)).collect();
    }
    out
}

fn append(a: &mut Mesh, b: &Mesh) {
    let (nv, ne, nf, nc) = (a.vert_count(), a.edge_count(), a.face_count(), a.corner_count());
    let (bv, be, bf, bc) = (b.vert_count(), b.edge_count(), b.face_count(), b.corner_count());
    fn cat<T: Clone>(a: &mut Buf<T>, b: &Buf<T>, na: usize, nb: usize, fill: T) {
        if a.is_empty() && b.is_empty() {
            return;
        }
        let v = a.make_mut();
        v.resize(na, fill.clone());
        if b.is_empty() { v.resize(na + nb, fill) } else { v.extend_from_slice(b) }
    }
    // material slots: same material, same slot
    if a.materials.is_empty() && bf > 0 && !b.materials.is_empty() && nf > 0 {
        a.materials.push(None);
    }
    let slots: Vec<u32> = b
        .materials
        .iter()
        .map(|m| match a.materials.iter().position(|x| x == m) {
            Some(i) => i as u32,
            None => {
                a.materials.push(m.clone());
                a.materials.len() as u32 - 1
            }
        })
        .collect();
    let bm: Vec<u32> = (0..bf).map(|f| { let s = b.material_of(f); slots.get(s as usize).copied().unwrap_or(s) }).collect();
    if bm.iter().any(|s| *s != 0) || !a.face_material.is_empty() {
        cat(&mut a.face_material, &bm.into(), nf, bf, 0);
    }
    if a.corner_normals.is_empty() != b.corner_normals.is_empty() {
        for m in [&mut *a, &mut b.clone()] {
            if m.corner_normals.is_empty() && m.corner_count() > 0 {
                m.corner_normals = corner_normals(m).into();
            }
        }
    }
    let bn: Buf<Vec3> = if !a.corner_normals.is_empty() && b.corner_normals.is_empty() { corner_normals(b).into() } else { b.corner_normals.clone() };
    cat(&mut a.corner_normals, &bn, nc, bc, Vec3::Z);
    let base = nv as u32;
    a.positions.make_mut().extend_from_slice(&b.positions);
    a.edges.make_mut().extend(b.edges.iter().map(|e| e.map(|v| v + base)));
    if bf > 0 {
        let o = a.face_offsets.make_mut();
        if o.is_empty() {
            o.push(0);
        }
        o.extend(b.face_offsets[1..].iter().map(|x| x + nc as u32));
    }
    a.corner_verts.make_mut().extend(b.corner_verts.iter().map(|v| v + base));
    a.corner_edges.make_mut().extend(b.corner_edges.iter().map(|e| e + ne as u32));
    cat(&mut a.face_smooth, &b.face_smooth, nf, bf, 0);
    cat(&mut a.edge_sharp, &b.edge_sharp, ne, be, 0);
    cat(&mut a.edge_seam, &b.edge_seam, ne, be, 0);
    cat(&mut a.edge_crease, &b.edge_crease, ne, be, 0.0);
    cat(&mut a.edge_bevel_weight, &b.edge_bevel_weight, ne, be, 0.0);
    cat(&mut a.vert_select, &b.vert_select, nv, bv, 0);
    cat(&mut a.edge_select, &b.edge_select, ne, be, 0);
    cat(&mut a.face_select, &b.face_select, nf, bf, 0);
    // UVs by name; a mesh with a single map joins whatever single map the other has
    let single = a.uv_maps.len() == 1 && b.uv_maps.len() == 1;
    for u in &b.uv_maps {
        let i = match a.uv_maps.iter().position(|x| x.name == u.name) {
            Some(i) => i,
            None if single => 0,
            None => {
                a.uv_maps.push(UvMap { name: u.name.clone(), data: Buf::new() });
                a.uv_maps.len() - 1
            }
        };
        cat(&mut a.uv_maps[i].data, &u.data, nc, bc, Vec2::ZERO);
    }
    for u in &mut a.uv_maps {
        u.data.make_mut().resize(nc + bc, Vec2::ZERO);
    }
    for c in &b.colors {
        let i = match a.colors.iter().position(|x| x.name == c.name && x.domain == c.domain) {
            Some(i) => i,
            None => {
                a.colors.push(ColorAttribute { name: c.name.clone(), domain: c.domain, data: Buf::new() });
                a.colors.len() - 1
            }
        };
        let (na, nb) = if c.domain == Domain::Corner { (nc, bc) } else { (nv, bv) };
        cat(&mut a.colors[i].data, &c.data, na, nb, [1.0; 4]);
    }
    for c in &mut a.colors {
        let n = if c.domain == Domain::Corner { nc + bc } else { nv + bv };
        c.data.make_mut().resize(n, [1.0; 4]);
    }
    let groups: Vec<u32> = b
        .vertex_groups
        .iter()
        .map(|g| match a.vertex_groups.iter().position(|x| x == g) {
            Some(i) => i as u32,
            None => {
                a.vertex_groups.push(g.clone());
                a.vertex_groups.len() as u32 - 1
            }
        })
        .collect();
    if !a.deform.is_empty() || !b.deform.is_empty() {
        let mut rows = a.deform.to_rows(nv);
        rows.extend((0..bv).map(|v| b.deform.of(v).iter().map(|w| VertWeight { group: groups[w.group as usize], weight: w.weight }).collect()));
        a.deform = Deform::from_rows(&rows);
    }
    if !a.shape_keys.is_empty() || !b.shape_keys.is_empty() {
        for k in &b.shape_keys {
            if !a.shape_keys.iter().any(|x| x.name == k.name) {
                let basis = a.shape_keys.first().map_or_else(|| a.positions[..nv].iter().copied().collect(), |k| k.positions.clone());
                a.shape_keys.push(ShapeKey { name: k.name.clone(), positions: basis });
            }
        }
        for k in &mut a.shape_keys {
            let from = b.shape_keys.iter().find(|x| x.name == k.name).map_or(&b.positions, |x| &x.positions);
            k.positions.make_mut().extend_from_slice(from);
        }
    }
    let count = |d: Domain| match d {
        Domain::Point => (nv, bv),
        Domain::Edge => (ne, be),
        Domain::Face => (nf, bf),
        Domain::Corner => (nc, bc),
    };
    fn same(a: &AttributeData, b: &AttributeData) -> bool {
        std::mem::discriminant(a) == std::mem::discriminant(b)
    }
    for x in &b.attributes {
        if !a.attributes.iter().any(|y| y.name == x.name && y.domain == x.domain && same(&y.data, &x.data)) {
            let data = match x.data {
                AttributeData::Float(_) => AttributeData::Float(Buf::new()),
                AttributeData::Int(_) => AttributeData::Int(Buf::new()),
                AttributeData::Vector(_) => AttributeData::Vector(Buf::new()),
                AttributeData::Color(_) => AttributeData::Color(Buf::new()),
            };
            a.attributes.push(Attribute { name: x.name.clone(), domain: x.domain, data });
        }
    }
    for y in &mut a.attributes {
        let x = b.attributes.iter().find(|x| y.name == x.name && y.domain == x.domain && same(&y.data, &x.data)).map(|x| &x.data);
        let (na, nb) = count(y.domain);
        macro_rules! go {
            ($d:ident, $v:ident, $zero:expr) => {{
                let v = $d.make_mut();
                v.resize(na, $zero);
                if let Some(AttributeData::$v(s)) = x { v.extend_from_slice(s) }
                v.resize(na + nb, $zero);
            }};
        }
        match &mut y.data {
            AttributeData::Float(d) => go!(d, Float, 0.0),
            AttributeData::Int(d) => go!(d, Int, 0),
            AttributeData::Vector(d) => go!(d, Vector, Vec3::ZERO),
            AttributeData::Color(d) => go!(d, Color, [0.0; 4]),
        }
    }
}

/// Numbers that tell whether a mesh is what it should be; used by tests all over the crate.
#[cfg(test)]
pub(crate) mod measure {
    use super::*;
    pub fn volume(m: &Mesh) -> f64 {
        let (t, _) = m.triangulate();
        t.iter().map(|t| { let q = t.map(|c| m.positions[m.corner_verts[c as usize] as usize].as_dvec3()); q[0].dot(q[1].cross(q[2])) / 6.0 }).sum()
    }
    pub fn area(m: &Mesh) -> f64 {
        (0..m.face_count()).map(|f| m.face_normal_raw(f).length() as f64 * 0.5).sum()
    }
    /// Edges that are not used exactly once in each direction.
    pub fn open_edges(m: &Mesh) -> usize {
        let mut n = vec![[0u32; 2]; m.edge_count()];
        for (c, e) in m.corner_edges.iter().enumerate() {
            n[*e as usize][(m.edges[*e as usize][0] == m.corner_verts[c]) as usize] += 1;
        }
        n.iter().filter(|n| **n != [1, 1]).count()
    }
    pub fn counts(m: &Mesh) -> (usize, usize, usize) {
        (m.vert_count(), m.edge_count(), m.face_count())
    }
    pub fn prim(name: &str) -> Mesh {
        Primitive::from_name(name).unwrap().build()
    }
    pub fn assert_close(a: f64, b: f64, tol: f64, what: &str) {
        assert!((a - b).abs() <= tol, "{what}: {a}, expected {b}");
    }
}

#[cfg(test)]
mod tests {
    use super::measure::*;
    use super::*;

    #[test]
    fn copy_keeps_everything() {
        let mut m = prim("cylinder");
        m.edge_crease = (0..m.edge_count()).map(|i| i as f32 / 100.0).collect();
        m.vertex_groups = vec!["A".into()];
        m.deform = Deform::from_rows(&(0..m.vert_count()).map(|i| vec![VertWeight { group: 0, weight: i as f32 / 64.0 }]).collect::<Vec<_>>());
        m.attributes.push(Attribute { name: "x".into(), domain: Domain::Face, data: AttributeData::Int((0..m.face_count() as i32).collect()) });
        let mut b = Build::new(&m);
        b.copy_all(Mat3::IDENTITY, false, |p| p);
        let c = b.finish();
        c.validate().unwrap();
        assert_eq!(c, Mesh { primitive: None, ..m.clone() });
        let mirrored = transformed(&m, &Affine3A::from_scale(vec3(-1.0, 1.0, 1.0)));
        mirrored.validate().unwrap();
        assert_close(volume(&mirrored), volume(&m), 1e-4, "mirrored volume");
        let two = join(&[(&m, Affine3A::IDENTITY), (&m, Affine3A::from_translation(vec3(5.0, 0.0, 0.0)))]);
        two.validate().unwrap();
        assert_close(volume(&two), 2.0 * volume(&m), 1e-4, "joined volume");
        assert_eq!((two.edge_crease.len(), two.vertex_groups.len()), (m.edge_count() * 2, 1));
    }
    #[test]
    fn edges_of_a_huge_fan() {
        let n = 5000u32;
        let mut off = vec![0];
        let mut cv = vec![];
        for i in 0..n {
            cv.extend([0, 1 + i, 1 + (i + 1) % n]);
            off.push(cv.len() as u32);
        }
        let (e, ce, _) = derive_edges(n as usize + 1, &off, &cv, &[]);
        assert_eq!(e.len(), 2 * n as usize);
        assert!(ce.iter().all(|e| *e < 2 * n));
    }
    #[test]
    fn polygon_weights_reproduce_the_point() {
        let poly = [vec3(0.0, 0.0, 0.0), vec3(2.0, 0.0, 0.0), vec3(2.5, 1.0, 0.0), vec3(1.0, 2.0, 0.0), vec3(-0.5, 1.0, 0.0)];
        let mut w = vec![];
        for p in [vec3(1.0, 1.0, 0.0), vec3(1.0, 0.0, 0.0), poly[2], vec3(0.1, 0.05, 0.0)] {
            polygon_weights(&poly, p, &mut w);
            let q: Vec3 = poly.iter().zip(&w).map(|(a, w)| *a * *w).sum();
            assert!(q.distance(p) < 1e-4, "{p} -> {q}");
        }
    }
}
