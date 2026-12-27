//! Union, difference and intersection.
//!
//! The cutting itself is done by the `boolmesh` crate, which is exact but takes closed triangle
//! meshes only. This file turns real models into such meshes (faces that touch, open ones, shells
//! that overlap) and makes clean polygons with all their data out of the triangles that come back.

use crate::carry::*;
use crate::fill;
use boolmesh::prelude::{Manifold, OpType, compute_boolean};
use genga_core::glam::{DAffine3, DVec3, dvec3};
use genga_core::*;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};

/// The number of the face a triangle was cut from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Tag(f64);
impl std::ops::Add for Tag {
    type Output = Tag;
    fn add(self, o: Tag) -> Tag {
        Tag(self.0 + o.0)
    }
}
impl std::ops::Mul<f64> for Tag {
    type Output = Tag;
    fn mul(self, f: f64) -> Tag {
        Tag(self.0 * f)
    }
}
type Solid = Manifold<Tag>;

/// What a face number stands for beyond the faces that really exist.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Extra {
    /// closes a hole of the input; looks like this face
    Lid(u32),
    /// the other side of this face of an open surface
    Behind(u32),
    /// the narrow side of an open surface
    Rim,
}

/// A closed piece of the input.
struct Shell {
    /// vertices of the joined mesh, or beyond them those made on the way
    tris: Vec<[u32; 3]>,
    tag: Vec<u32>,
    lo: DVec3,
    hi: DVec3,
    /// a thin slab that stands for an open surface
    sheet: bool,
    /// a cavity inside another shell
    hollow: bool,
}

/// Combine `m` with other meshes, whose matrices put them into the space of `m`. Several are used
/// one after the other. The faces of `m` come first in the result, in their old order.
///
/// Open meshes work too: small holes are closed for the calculation, and a surface such as a plane
/// cuts like the solid behind it (its normals point to what stays in a difference). Loose edges
/// and vertices are dropped.
pub fn boolean(m: &Mesh, with: &[(&Mesh, Affine3A)], op: BooleanOp) -> Result<Mesh> {
    let with: Vec<(&Mesh, Affine3A)> = with.iter().filter(|(o, _)| o.face_count() > 0 || op == BooleanOp::Intersect).copied().collect();
    if with.is_empty() || (m.face_count() == 0 && op != BooleanOp::Union) {
        return Ok(m.clone());
    }
    let mut parts = vec![(m, Affine3A::IDENTITY)];
    parts.extend(&with);
    let all = join(&parts);
    if !all.positions.iter().all(|p| p.is_finite()) {
        return Err(Error::invalid("boolean: a mesh has vertices that are not at finite positions, or an object is scaled to 0"));
    }
    let mut w = Work::new(&all, &parts); 
    let mut face = 0;
    let shells: Vec<Vec<Shell>> = parts
        .iter()
        .map(|(p, _)| {
            face += p.face_count();
            w.shells(face - p.face_count()..face)
        })
        .collect();
    w.run(shells, op)
}

struct Work<'a> {
    all: &'a Mesh,
    /// exact positions, nearly equal coordinates made equal; more are added at the end
    pos: Vec<DVec3>,
    /// the vertex of `all` that each of `pos` stands for
    origin: Vec<u32>,
    size: f64,
    /// number of faces up to each mesh
    ends: Vec<usize>,
    /// first face that belongs to another mesh
    own_faces: usize,
    own_verts: usize,
    extra: Vec<Extra>,
    /// per face: number of the open surface it is part of
    sheet_of: Vec<u32>,
    sheets: u32,
}

impl<'a> Work<'a> {
    fn new(all: &'a Mesh, parts: &[(&Mesh, Affine3A)]) -> Self {
        let mut pos: Vec<DVec3> = Vec::with_capacity(all.vert_count());
        for (m, t) in parts {
            let t = DAffine3::from_mat3_translation(glam::Mat3::from(t.matrix3).as_dmat3(), DVec3::from(t.translation.as_dvec3()));
            pos.extend(m.positions.iter().map(|p| t.transform_point3(p.as_dvec3())));
        }
        let size = pos.iter().fold(0.0f64, |a, p| a.max(p.abs().max_element())).max(1e-30);
        // Faces that should lie in one plane rarely do after a rotation or a move: make coordinates
        // that differ by rounding only the same, preferring those of the first mesh.
        let own = parts[0].0.vert_count();
        let near = size * 4e-7;
        let axes: Vec<Vec<f64>> = (0..3)
            .into_par_iter()
            .map(|k| {
                let mut order: Vec<u32> = (0..pos.len() as u32).collect();
                order.par_sort_unstable_by(|a, b| pos[*a as usize][k].total_cmp(&pos[*b as usize][k]));
                let mut out = vec![0.0; pos.len()];
                let mut s = 0;
                while s < order.len() {
                    let start = pos[order[s] as usize][k];
                    let n = order[s..].iter().take_while(|v| pos[**v as usize][k] <= start + near).count();
                    let run = &order[s..s + n];
                    let to = run.iter().find(|v| (**v as usize) < own).map_or(start, |v| pos[*v as usize][k]);
                    run.iter().for_each(|v| out[*v as usize] = to);
                    s += n;
                }
                out
            })
            .collect();
        for (i, p) in pos.iter_mut().enumerate() {
            *p = dvec3(axes[0][i], axes[1][i], axes[2][i]);
        }
        let ends = parts.iter().scan(0, |n, p| { *n += p.0.face_count(); Some(*n) }).collect();
        Work { all, ends, origin: (0..pos.len() as u32).collect(), pos, size, own_faces: parts[0].0.face_count(), own_verts: own, extra: vec![], sheet_of: vec![NONE; all.face_count()], sheets: 0 }
    }
    fn add(&mut self, p: DVec3, origin: u32) -> u32 {
        self.pos.push(p);
        self.origin.push(origin);
        self.pos.len() as u32 - 1
    }
    fn extra(&mut self, e: Extra) -> u32 {
        self.extra.push(e);
        (self.all.face_count() + self.extra.len() - 1) as u32
    }
    fn extra_of(&self, tag: u32) -> Option<Extra> {
        self.extra.get((tag as usize).wrapping_sub(self.all.face_count())).copied()
    }

    /// Closed pieces made of these faces.
    fn shells(&mut self, faces: std::ops::Range<usize>) -> Vec<Shell> {
        let m = self.all;
        let mut tris: Vec<[u32; 3]> = vec![];
        let mut tag: Vec<u32> = vec![];
        {
            let r = if faces.is_empty() { 0..0 } else { m.face_offsets[faces.start] as usize..m.face_offsets[faces.end] as usize };
            let part = Mesh { positions: m.positions.clone(), corner_verts: m.corner_verts[r.clone()].to_vec().into(), face_offsets: m.face_offsets[faces.start..=faces.end].iter().map(|o| o - r.start as u32).collect(), ..Default::default() };
            let (t, f) = fill::triangles(&part);
            for (t, f) in t.iter().zip(f) {
                let t = t.map(|c| part.corner_verts[c as usize]);
                if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                    tris.push(t);
                    tag.push(f + faces.start as u32);
                }
            }
        }
        // sides that match up, first by vertex number, then by position
        let mut sides = Sides::new(&tris);
        let clean = sides.closed();
        if !clean {
            let mut at: HashMap<[u64; 3], u32> = HashMap::new();
            let open = sides.loose_verts();
            for v in &open {
                at.entry(bits(self.pos[*v as usize])).or_insert(*v);
            }
            let go: HashMap<u32, u32> = open.iter().map(|v| (*v, at[&bits(self.pos[*v as usize])])).collect();
            let old = std::mem::take(&mut tris);
            let tags = std::mem::take(&mut tag);
            for (t, f) in old.into_iter().zip(tags) {
                let t = t.map(|v| *go.get(&v).unwrap_or(&v));
                if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                    tris.push(t);
                    tag.push(f);
                }
            }
        }
        if !clean {
            make_consistent(&mut tris);
            sides = Sides::new(&tris);
        }
        let twin = sides.pair(&tris, &self.pos);
        // pieces, by their sides
        let mut sets = Sets::new(tris.len());
        for (h, t) in twin.iter().enumerate() {
            if *t != NONE {
                sets.join(h as u32 / 3, t / 3);
            }
        }
        let mut groups: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for t in 0..tris.len() as u32 {
            groups.entry(sets.find(t)).or_default().push(t);
        }
        let mut out: Vec<Shell> = groups.into_values().map(|g| self.close(&tris, &tag, &twin, &g)).collect();
        // a piece that is inside out is turned, unless it is a cavity
        let volumes: Vec<f64> = out.iter().map(|s| s.tris.iter().map(|t| { let [a, b, c] = t.map(|v| self.pos[v as usize]); a.dot(b.cross(c)) }).sum()).collect();
        for i in 0..out.len() {
            if volumes[i] < 0.0 && !out[i].sheet {
                if (0..out.len()).any(|j| volumes[j] > 0.0 && inside(&out[i], &out[j])) {
                    out[i].hollow = true;
                } else {
                    out[i].tris.iter_mut().for_each(|t| t.swap(1, 2));
                }
            }
        }
        // cavities last, so that the shell around them has its place already
        out.sort_by_key(|s| s.hollow);
        if !(clean && self.is_simple(&tris, &twin)) {
            self.own_verts(&mut out);
        }
        out
    }
    /// One fan of triangles around every vertex, and no two vertices in the same place?
    fn is_simple(&self, tris: &[[u32; 3]], twin: &[u32]) -> bool {
        // with one fan each, walking round a vertex once meets all of its corners
        let mut uses = vec![0u32; self.pos.len()];
        tris.iter().flatten().for_each(|v| uses[*v as usize] += 1);
        let mut seen: HashSet<[u64; 3]> = HashSet::with_capacity(tris.len() / 2);
        let mut done = vec![false; self.pos.len()];
        for h in 0..tris.len() as u32 * 3 {
            let v = tris[h as usize / 3][h as usize % 3] as usize;
            if std::mem::replace(&mut done[v], true) {
                continue;
            }
            let (mut x, mut n) = (h, 0);
            loop {
                n += 1;
                x = next_side(twin[x as usize]);
                if x == h {
                    break;
                }
            }
            if n != uses[v] || !seen.insert(bits(self.pos[v])) {
                return false;
            }
        }
        true
    }

    /// One connected piece, made watertight.
    fn close(&mut self, tris: &[[u32; 3]], tag: &[u32], twin: &[u32], group: &[u32]) -> Shell {
        let mut s = Shell { tris: group.iter().map(|t| tris[*t as usize]).collect(), tag: group.iter().map(|t| tag[*t as usize]).collect(), lo: DVec3::INFINITY, hi: DVec3::NEG_INFINITY, sheet: false, hollow: false };
        let open: Vec<u32> = group.iter().flat_map(|t| [t * 3, t * 3 + 1, t * 3 + 2]).filter(|h| twin[*h as usize] == NONE).collect();
        if !open.is_empty() {
            let mut lids: Vec<(Vec<[u32; 3]>, u32)> = vec![];
            let mut done: HashSet<u32> = HashSet::new();
            for start in &open {
                if done.contains(start) {
                    continue;
                }
                // follow the border; the lid runs the other way round
                let mut ring = vec![];
                let mut h = *start;
                while done.insert(h) {
                    ring.push(tris[h as usize / 3][h as usize % 3]);
                    h = next_side(h);
                    while twin[h as usize] != NONE {
                        h = next_side(twin[h as usize]);
                    }
                }
                ring.reverse();
                let p: Vec<DVec3> = ring.iter().map(|v| self.pos[*v as usize]).collect();
                let n = (0..p.len()).fold(DVec3::ZERO, |a, i| a + (p[i] - p[0]).cross(p[(i + 1) % p.len()] - p[0]));
                let plane = fill::Plane::new(n);
                let flat: Vec<_> = p.iter().map(|p| plane.flat(*p)).collect();
                let lid = match fill::outlines(&[&flat]).filter(|t| t.len() + 2 == ring.len()) {
                    Some(t) => t.iter().map(|t| t.map(|i| ring[i as usize])).collect(),
                    None => {
                        let c = self.add(p.iter().sum::<DVec3>() / p.len() as f64, NONE);
                        (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()], c]).collect()
                    }
                };
                lids.push((lid, tag[*start as usize / 3]));
            }
            let area = |t: &[u32; 3]| { let [a, b, c] = t.map(|v| self.pos[v as usize]); (b - a).cross(c - a).length() };
            let lid_area: f64 = lids.iter().flat_map(|l| &l.0).map(area).sum();
            let own_area: f64 = s.tris.iter().map(area).sum();
            if lid_area > own_area * 0.75 || own_area == 0.0 {
                self.slab(&mut s, tris, &open);
            } else {
                for (lid, face) in lids {
                    let id = self.extra(Extra::Lid(face));
                    s.tag.resize(s.tag.len() + lid.len(), id);
                    s.tris.extend(lid);
                }
            }
        }
        for v in s.tris.iter().flatten() {
            let p = self.pos[*v as usize];
            s.lo = s.lo.min(p);
            s.hi = s.hi.max(p);
        }
        s
    }
    /// An open surface becomes a slab so thin that it vanishes when positions are rounded.
    fn slab(&mut self, s: &mut Shell, tris: &[[u32; 3]], open: &[u32]) {
        s.sheet = true;
        let mut normal: BTreeMap<u32, DVec3> = BTreeMap::new();
        for t in &s.tris {
            let [a, b, c] = t.map(|v| self.pos[v as usize]);
            let n = (b - a).cross(c - a).normalize_or_zero();
            t.iter().for_each(|v| *normal.entry(*v).or_default() += n);
        }
        let back: HashMap<u32, u32> = normal.iter().map(|(v, n)| (*v, self.add(self.pos[*v as usize] - n.normalize_or(DVec3::Z) * self.size * 1e-9, self.origin[*v as usize]))).collect();
        let mut behind: HashMap<u32, u32> = HashMap::new();
        for i in 0..s.tris.len() {
            let (t, f) = (s.tris[i], s.tag[i]);
            self.sheet_of[f as usize] = self.sheets;
            let id = *behind.entry(f).or_insert_with(|| self.extra(Extra::Behind(f)));
            s.tris.push([back[&t[0]], back[&t[2]], back[&t[1]]]);
            s.tag.push(id);
        }
        let rim = self.extra(Extra::Rim);
        for h in open {
            let t = tris[*h as usize / 3];
            let (a, b) = (t[*h as usize % 3], t[(*h as usize + 1) % 3]);
            s.tris.extend([[b, a, back[&a]], [b, back[&a], back[&b]]]);
            s.tag.extend([rim, rim]);
        }
        self.sheets += 1;
    }

    /// Give every fan of triangles its own vertex, each at a position of its own: `boolmesh` takes
    /// equal positions for the same vertex.
    fn own_verts(&mut self, shells: &mut [Shell]) {
        let mut taken: HashSet<[u64; 3]> = HashSet::new();
        for s in shells {
            for _ in 0..8 {
                let twin = Sides::new(&s.tris).pair(&s.tris, &self.pos);
                let mut sets = Sets::new(s.tris.len() * 3);
                for (h, t) in twin.iter().enumerate() {
                    if *t != NONE {
                        // the side ends where its twin starts
                        sets.join(next_side(h as u32), *t);
                    }
                }
                let mut verts: HashMap<u32, u32> = HashMap::new();
                for c in 0..s.tris.len() * 3 {
                    let root = sets.find(c as u32);
                    let old = s.tris[c / 3][c % 3];
                    let new = *verts.entry(root).or_insert_with(|| {
                        let mut p = self.pos[old as usize];
                        if taken.insert(bits(p)) {
                            return old;
                        }
                        // far below what the result is rounded to
                        while !taken.insert(bits(p)) {
                            p += dvec3(1.0, -0.7, 0.3) * (self.size * 1e-13);
                        }
                        self.add(p, self.origin[old as usize])
                    });
                    s.tris[c / 3][c % 3] = new;
                }
                // two different sides between the same vertices: cut one of them in half
                let sides = Sides::new(&s.tris);
                let twice: Vec<(u32, u32)> = sides.runs().filter(|r| r.len() > 2).map(|r| (r[0].1, twin[r[0].1 as usize])).filter(|p| p.1 != NONE).collect();
                if twice.is_empty() {
                    break;
                }
                let mut touched: HashSet<u32> = HashSet::new();
                for (h, t) in twice {
                    if !touched.insert(h / 3) || !touched.insert(t / 3) {
                        continue;
                    }
                    let (a, b) = (s.tris[h as usize / 3][h as usize % 3], s.tris[t as usize / 3][t as usize % 3]);
                    let mid = self.add((self.pos[a as usize] + self.pos[b as usize]) * 0.5, NONE);
                    for h in [h, t] {
                        let (i, k) = (h as usize / 3, h as usize % 3);
                        let mut other = s.tris[i];
                        s.tris[i][(k + 1) % 3] = mid;
                        other[k] = mid;
                        s.tris.push(other);
                        s.tag.push(s.tag[i]);
                    }
                }
                // positions given out in this round are given again
                for v in verts.values() {
                    taken.remove(&bits(self.pos[*v as usize]));
                }
            }
        }
    }

    fn solid(&self, shells: &[&Shell]) -> Result<Option<Solid>> {
        let n: usize = shells.iter().map(|s| s.tris.len()).sum();
        if n == 0 {
            return Ok(None);
        }
        let mut slot: HashMap<u32, usize> = HashMap::with_capacity(n);
        let (mut pos, mut idx, mut val) = (Vec::with_capacity(n * 2), Vec::with_capacity(n * 3), Vec::with_capacity(n * 3));
        for s in shells {
            for (t, tag) in s.tris.iter().zip(&s.tag) {
                for v in t {
                    let next = pos.len() / 3;
                    idx.push(*slot.entry(*v).or_insert_with(|| {
                        pos.extend((self.pos[*v as usize] + 0.0).to_array());
                        next
                    }));
                    val.push(Tag(*tag as f64));
                }
            }
        }
        guard(|| Manifold::new_with_values(&pos, &idx, &val)).map(|m| m.map(by_face))
    }

    fn run(&self, shells: Vec<Vec<Shell>>, op: BooleanOp) -> Result<Mesh> {
        use BooleanOp::*;
        let near = DVec3::splat(self.size * 1e-6);
        let meet = |a: &Shell, b: &Shell| (a.lo - near).cmple(b.hi).all() && (b.lo - near).cmple(a.hi).all();
        let hit = |s: &Shell, list: &[Shell]| list.iter().any(|o| meet(s, o));
        let (own, others) = shells.split_first().unwrap();
        let mut plain: Vec<&Shell> = vec![];
        // pieces out of reach stay as they are; an open surface may reach further than its size
        let reach = |s: &&Shell| match op {
            Intersect => others.iter().all(|o| hit(s, o) || o.iter().any(|x| x.sheet)),
            _ => others.iter().any(|o| hit(s, o) || (op == Difference && o.iter().any(|x| x.sheet))),
        };
        let (near_own, far): (Vec<&Shell>, Vec<&Shell>) = own.iter().partition(reach);
        if op != Intersect {
            plain.extend(far);
        }
        let (flat, thick): (Vec<&Shell>, Vec<&Shell>) = near_own.into_iter().partition(|s| s.sheet);
        let mut out: Vec<Solid> = vec![];
        let mut front: Vec<Solid> = vec![];
        let others: Vec<(Vec<&Shell>, Vec<&Shell>)> = others.iter().map(|o| o.iter().partition(|s| !s.sheet)).collect();
        let solids: Vec<&Shell> = others.iter().flat_map(|o| &o.0).copied().collect();
        let mut list: Vec<&Shell> = vec![];
        match op {
            Union => {
                for s in &solids {
                    let alone = !hit(s, own) && !solids.iter().any(|o| !std::ptr::eq(*s, *o) && meet(s, o));
                    if alone { plain.push(s) } else { list.push(s) }
                }
            }
            Difference => list.extend(solids.iter().filter(|s| hit(s, own))),
            Intersect => {}
        }
        let (body, list): (_, Result<Vec<Option<Solid>>>) = rayon::join(|| self.fuse(&thick, &meet), || batches(&list, &meet).par_iter().map(|b| self.solid(b)).collect());
        let (mut body, list) = (body?, list?);
        // open surfaces of the first mesh, cut by solids; only their front is kept
        let mut skin = self.solid(&flat)?;
        match op {
            Union => {
                for b in list {
                    skin = apply(skin, b.clone(), Difference)?;
                    body = apply(body, b, Union)?;
                }
                let sheets: Vec<&Shell> = others.iter().flat_map(|o| &o.1).copied().collect();
                let mut skin = self.solid(&sheets)?;
                for b in batches(&thick, &meet) {
                    skin = apply(skin, self.solid(&b)?, Difference)?;
                }
                front.extend(skin);
            }
            Difference => {
                for b in list {
                    skin = apply(skin, b.clone(), op)?;
                    body = apply(body, b, op)?;
                }
                for s in others.iter().flat_map(|o| &o.1) {
                    let b = self.solid(&[s])?;
                    skin = apply(skin, b.clone(), op)?;
                    body = apply(body, b, op)?;
                }
            }
            Intersect => {
                for (thick, flat) in &others {
                    if thick.is_empty() && !flat.is_empty() {
                        for s in flat {
                            let b = self.solid(&[s])?;
                            skin = apply(skin, b.clone(), Difference)?;
                            body = apply(body, b, Difference)?;
                        }
                    } else {
                        let b = self.fuse(&thick.iter().filter(|s| hit(s, own)).copied().collect::<Vec<_>>(), &meet)?;
                        skin = apply(skin, b.clone(), op)?;
                        body = apply(body, b, op)?;
                    }
                }
            }
        }
        out.extend(body);
        front.extend(skin);
        let mut faces = Faces { work: self, op, at: HashMap::new(), used: vec![false; self.all.vert_count()], made: vec![], list: vec![] };
        for s in shells.iter().flatten() {
            for v in s.tris.iter().flatten() {
                faces.at.insert(bits(self.pos[*v as usize]), self.origin[*v as usize]);
            }
        }
        faces.plain(&plain);
        out.iter().for_each(|s| faces.collect(s, false));
        front.iter().for_each(|s| faces.collect(s, true));
        faces.straighten(); 
        Ok(faces.finish())
    }
    /// Shells of one mesh that overlap count once.
    fn fuse(&self, shells: &[&Shell], meet: &impl Fn(&Shell, &Shell) -> bool) -> Result<Option<Solid>> {
        let list = batches(shells, meet);
        if list.len() > 40 {
            return self.solid(shells);
        }
        let mut now = None;
        for b in list {
            now = apply(now, self.solid(&b)?, BooleanOp::Union)?;
        }
        Ok(now)
    }
}

/// The result as polygons.
struct Faces<'a> {
    work: &'a Work<'a>,
    op: BooleanOp,
    /// which old vertex is at this position
    at: HashMap<[u64; 3], u32>,
    /// old vertices that are part of the result
    used: Vec<bool>,
    /// new vertices, numbered after the old ones: position and the old vertex they copy
    made: Vec<(Vec3, u32)>,
    /// face number and vertices
    list: Vec<(u32, Vec<u32>)>,
}
impl Faces<'_> {
    fn plain(&mut self, shells: &[&Shell]) {
        let m = self.work.all;
        let mut faces: Vec<u32> = shells.iter().flat_map(|s| s.tag.iter().copied()).filter(|f| (*f as usize) < m.face_count()).collect();
        faces.sort_unstable();
        faces.dedup();
        for f in faces {
            let v = m.face_verts(f as usize).to_vec();
            v.iter().for_each(|v| self.used[*v as usize] = true);
            self.list.push((f, v));
        }
    }
    /// Is a cut surface with this number part of the result?
    fn wanted(&self, tag: u32, front: bool) -> bool {
        let w = self.work;
        match w.extra_of(tag) {
            None => !front || w.sheet_of[tag as usize] != NONE,
            Some(Extra::Rim) => false,
            Some(Extra::Behind(f)) => !front && f as usize >= w.own_faces && self.op != BooleanOp::Union,
            Some(Extra::Lid(f)) => !front && f as usize >= w.own_faces && self.op != BooleanOp::Union,
        }
    }
    /// Turn triangles into polygons. `front`: these are open surfaces, only one side counts.
    fn collect(&mut self, s: &Solid, front: bool) {
        let w = self.work;
        let n = s.hs.len() / 3;
        let tag: Vec<u32> = (0..n).map(|t| tag_of(s, t)).collect();
        let mut keep: Vec<bool> = tag.iter().map(|t| self.wanted(*t, front)).collect();
        if front && self.op != BooleanOp::Union {
            // the open surfaces of the other meshes only divide
            keep.iter_mut().zip(&tag).for_each(|(k, t)| *k &= (*t as usize) < w.own_faces);
        }
        self.drop_sides(s, &tag, &mut keep);
        let same: Vec<bool> = (0..s.hs.len()).map(|h| { let (a, b) = (h / 3, s.hs[h].pair / 3); keep[a] && keep[b] && tag[a] == tag[b] }).collect();
        // vertices: the first use of an old vertex keeps its number
        let mut vert = vec![NONE; s.ps.len()];
        let mut vert_of = |me: &mut Self, v: usize| {
            if vert[v] == NONE {
                let p = dvec3(s.ps[v].x, s.ps[v].y, s.ps[v].z);
                let old = me.at.get(&bits(p)).copied().unwrap_or(NONE);
                vert[v] = if old != NONE && !std::mem::replace(&mut me.used[old as usize], true) {
                    old
                } else {
                    me.made.push((if old == NONE { p.as_vec3() } else { w.all.positions[old as usize] }, old));
                    (w.all.vert_count() + me.made.len() - 1) as u32
                };
            }
            vert[v]
        };
        let mut done = vec![false; n];
        let mut stamp = vec![NONE; s.ps.len()];
        for t in 0..n {
            if !keep[t] || done[t] {
                continue;
            }
            done[t] = true;
            let mut region = vec![t as u32];
            let mut i = 0;
            while i < region.len() {
                let h = region[i] as usize * 3;
                i += 1;
                for h in h..h + 3 {
                    let o = s.hs[h].pair / 3;
                    if same[h] && !done[o] {
                        done[o] = true;
                        region.push(o as u32);
                    }
                }
            }
            for ring in rings(s, &same, &region, &mut stamp, t as u32) {
                let ring = ring.into_iter().map(|v| vert_of(self, v as usize)).collect();
                self.list.push((tag[t], ring));
            }
        }
    }
    /// Where an open surface has cut a solid, keep the parts on the right side of it only.
    fn drop_sides(&self, s: &Solid, tag: &[u32], keep: &mut [bool]) {
        let w = self.work;
        if self.op == BooleanOp::Union || !w.sheet_of[w.own_faces..].iter().any(|s| *s != NONE) {
            return;
        }
        let mut sets = Sets::new(tag.len());
        for (h, x) in s.hs.iter().enumerate() {
            sets.join(h as u32 / 3, x.pair as u32 / 3);
        }
        // per part: touches the front, touches the back
        let mut touch: HashMap<u32, [bool; 2]> = HashMap::new();
        for (t, g) in tag.iter().enumerate() {
            let e = touch.entry(sets.find(t as u32)).or_default();
            match w.extra_of(*g) {
                None => e[0] |= *g as usize >= w.own_faces && w.sheet_of[*g as usize] != NONE,
                Some(Extra::Behind(f)) => e[1] |= f as usize >= w.own_faces,
                _ => {}
            }
        }
        // parts that are not touched at all: look at the nearest point of the surface
        if touch.values().any(|t| *t == [false; 2]) {
            let faces: Vec<Vec<u32>> = (w.own_faces..w.all.face_count()).filter(|f| w.sheet_of[*f] != NONE).map(|f| w.all.face_verts(f).to_vec()).collect();
            if let Ok(sheet) = Mesh::from_polygons(w.all.positions.to_vec(), &faces, &[]) {
                let tree = crate::bvh::MeshBvh::new(&sheet);
                for t in 0..tag.len() {
                    let e = touch.get_mut(&sets.find(t as u32)).unwrap();
                    if *e == [false; 2] {
                        let p = s.ps[s.hs[t * 3].tail];
                        let p = dvec3(p.x, p.y, p.z).as_vec3();
                        if let Some(h) = tree.nearest(p, f32::INFINITY) {
                            let n = sheet.face_normal_raw(h.face as usize);
                            *e = if (p - h.position).dot(n) >= 0.0 { [true, false] } else { [false, true] };
                        }
                    }
                }
            }
        }
        let want = if self.op == BooleanOp::Difference { 0 } else { 1 };
        for (t, k) in keep.iter_mut().enumerate() {
            let e = touch[&sets.find(t as u32)];
            *k &= e[want] || e == [false; 2];
        }
    }
    /// Take out new vertices in the middle of a straight side.
    fn straighten(&mut self) {
        let nv = self.work.all.vert_count();
        let near = self.work.size as f32 * 1e-6;
        loop {
            let mut next = vec![[NONE; 2]; self.made.len()];
            let mut bad = vec![false; self.made.len()];
            for (_, ring) in &self.list {
                for i in 0..ring.len() {
                    let Some(k) = (ring[i] as usize).checked_sub(nv) else { continue };
                    for o in [ring[(i + ring.len() - 1) % ring.len()], ring[(i + 1) % ring.len()]] {
                        match next[k].iter().position(|x| *x == o || *x == NONE) {
                            Some(j) => next[k][j] = o,
                            None => bad[k] = true,
                        }
                    }
                }
            }
            let pos = |v: u32| if (v as usize) < nv { self.work.all.positions[v as usize] } else { self.made[v as usize - nv].0 };
            let mut gone = vec![false; self.made.len()];
            for (k, [a, b]) in next.iter().enumerate() {
                if bad[k] || *b == NONE || self.made[k].1 != NONE {
                    continue;
                }
                if [*a, *b].iter().any(|v| (*v as usize).checked_sub(nv).is_some_and(|i| gone[i])) {
                    continue;
                }
                let (p, a, b) = (self.made[k].0, pos(*a), pos(*b));
                let d = (b - a).normalize_or_zero();
                let off = (p - a - d * (p - a).dot(d)).length();
                gone[k] = off <= near && off <= 0.02 * (b - a).length() && (p - a).dot(b - p) >= 0.0;
            }
            if !gone.contains(&true) {
                return;
            }
            for (_, ring) in &mut self.list {
                ring.retain(|v| (*v as usize).checked_sub(nv).is_none_or(|k| !gone[k]));
            }
            self.list.retain(|(_, r)| r.len() > 2);
        }
    }

    fn finish(mut self) -> Mesh {
        let (w, m) = (self.work, self.work.all);
        let nv = m.vert_count();
        self.list.sort_by_key(|f| f.0);
        let mut b = Build::with_capacity(m, nv, self.list.len(), self.list.len() * 4);
        // where new vertices lie in the face they were cut from
        let mut place: Vec<Vec<(u32, f32)>> = vec![vec![]; self.made.len()];
        struct Ring {
            face: u32,
            flip: bool,
            verts: Vec<u32>,
            from: Vec<Vec<(u32, f32)>>,
            edges: Vec<u32>,
        }
        let rings: Vec<Ring> = self
            .list
            .par_iter()
            .with_min_len(256)
            .map(|(tag, verts)| {
                let other = *tag as usize >= w.own_faces;
                let (face, flip, real) = match w.extra_of(*tag) {
                    None => (*tag, other && self.op == BooleanOp::Difference, true),
                    Some(Extra::Behind(f)) => (f, false, true),
                    Some(Extra::Lid(f)) => (f, false, false),
                    Some(Extra::Rim) => (0, false, false),
                };
                let n = verts.len();
                if !real {
                    return Ring { face, flip, verts: verts.clone(), from: vec![vec![]; n], edges: vec![NONE; n] };
                }
                let r = m.face_range(face as usize);
                let old = m.face_verts(face as usize);
                let poly: Vec<Vec3> = old.iter().map(|v| m.positions[*v as usize]).collect();
                let k = old.len();
                // corner of the old face that a vertex sits on
                let on = |v: u32| old.iter().position(|o| *o == v);
                let mut weights = vec![];
                let mut hint = 0;
                let from: Vec<Vec<(u32, f32)>> = verts
                    .iter()
                    .map(|v| {
                        let source = if (*v as usize) < nv { *v } else { self.made[*v as usize - nv].1 };
                        // corners usually come in order
                        let step = if flip { k - 1 } else { 1 };
                        let c = if source == NONE { None } else if old[hint] == source { Some(hint) } else { on(source) };
                        if let Some(c) = c {
                            hint = (c + step) % k;
                            return vec![(r.start as u32 + c as u32, 1.0)];
                        }
                        let p = if (*v as usize) < nv { m.positions[*v as usize] } else { self.made[*v as usize - nv].0 };
                        polygon_weights(&poly, p, &mut weights);
                        weights.iter().enumerate().filter(|(_, w)| w.abs() > 1e-6).map(|(i, w)| (r.start as u32 + i as u32, *w)).collect()
                    })
                    .collect();
                let edges = (0..n)
                    .map(|i| {
                        // both ends on the same old side?
                        let mut all: Vec<u32> = from[i].iter().chain(&from[(i + 1) % n]).map(|x| x.0 - r.start as u32).collect();
                        all.sort_unstable();
                        all.dedup();
                        match all[..] {
                            [a, b] if b == a + 1 => m.corner_edges[r.start + a as usize],
                            [0, b] if b as usize == k - 1 => m.corner_edges[r.start + b as usize],
                            _ => NONE,
                        }
                    })
                    .collect();
                Ring { face, flip, verts: verts.clone(), from, edges }
            })
            .collect();
        // corners of the others that lie on the first mesh get their data from there
        let mut own_place: HashMap<u32, Vec<(u32, f32)>> = HashMap::new();
        for (r, (tag, _)) in rings.iter().zip(&self.list) {
            for (v, from) in r.verts.iter().zip(&r.from) {
                let at = || from.iter().map(|(c, w)| (m.corner_verts[*c as usize], *w)).collect();
                match (*v as usize).checked_sub(nv) {
                    Some(k) if place[k].is_empty() => place[k] = at(),
                    _ if (*tag as usize) < w.own_faces && (w.own_verts..nv).contains(&(*v as usize)) => { own_place.entry(*v).or_insert_with(at); }
                    _ => {}
                }
            }
        }
        // old vertices first, in their order
        let mut new = vec![NONE; nv + self.made.len()];
        let mut seen = vec![false; new.len()];
        rings.iter().flat_map(|r| &r.verts).for_each(|v| seen[*v as usize] = true);
        for v in 0..new.len() {
            if seen[v] {
                new[v] = match v.checked_sub(nv) {
                    None => match own_place.get(&(v as u32)) {
                        Some(mix) => b.vert_mix(m.positions[v], mix),
                        None => b.vert(m.positions[v], v as u32),
                    },
                    Some(k) if self.made[k].1 != NONE => b.vert(self.made[k].0, self.made[k].1),
                    Some(k) => b.vert_mix(self.made[k].0, &place[k]),
                };
            }
        }
        let mut turned = false;
        for r in &rings {
            if r.flip != turned && !m.corner_normals.is_empty() {
                turned = r.flip;
                b.turn_normals(if turned { -Mat3::IDENTITY } else { Mat3::IDENTITY });
            }
            for i in 0..r.verts.len() {
                b.corner_mix(new[r.verts[i] as usize], &r.from[i], r.edges[i]);
            }
            b.end_face(r.face);
        }
        // rounding brings some vertices together
        let mut to: Vec<u32> = (0..b.pos.len() as u32).collect();
        let mut sets = Sets::new(to.len());
        let mut any = false;
        for f in 0..b.faces.len() {
            let r = b.offsets[f] as usize..b.offsets[f + 1] as usize;
            for c in r.clone() {
                let (u, v) = (b.corner_verts[c], b.corner_verts[if c + 1 == r.end { r.start } else { c + 1 }]);
                let (p, q) = (b.pos[u as usize], b.pos[v as usize]);
                if p.distance_squared(q) <= (p.abs().max_element() * 6e-7).powi(2) {
                    sets.join(u, v);
                    any = true;
                }
            }
        }
        if any {
            to.iter_mut().for_each(|v| *v = sets.find(*v));
            b.merge(&to);
        }
        let source = b.faces.clone();
        b.finish_with(|m| sharpen(m, |f| w.ends.partition_point(|e| *e <= source[f] as usize)))
    }
}

/// Where smooth faces of different meshes meet at an angle there is a hard edge.
fn sharpen(m: &mut Mesh, mesh_of: impl Fn(usize) -> usize) {
    if m.face_smooth.is_empty() || !m.face_smooth.contains(&1) {
        return;
    }
    let faces = corner_faces(m);
    let sides = edge_corners(m);
    let normals = m.face_normals();
    let hard: Vec<u32> = (0..m.edge_count() as u32)
        .filter(|e| match sides.of(*e as usize) {
            [a, b] => {
                let (a, b) = (faces[*a as usize] as usize, faces[*b as usize] as usize);
                mesh_of(a) != mesh_of(b) && m.is_smooth(a) && m.is_smooth(b) && normals[a].dot(normals[b]) < 0.866
            }
            _ => false,
        })
        .collect();
    if !hard.is_empty() {
        let n = m.edge_count();
        let s = m.edge_sharp.make_mut();
        s.resize(n, 0);
        hard.iter().for_each(|e| s[*e as usize] = 1);
    }
}

/// Outlines of a connected set of triangles, as vertices of `s`. An area with holes is cut into
/// several outlines, along sides that are as short as possible.
fn rings(s: &Solid, same: &[bool], region: &[u32], stamp: &mut [u32], id: u32) -> Vec<Vec<u32>> {
    let start = |h: usize| s.hs[h].tail as u32;
    if let [t] = region {
        return vec![(0..3).map(|i| start(*t as usize * 3 + i)).collect()];
    }
    let sides = || region.iter().flat_map(|t| (0..3).map(move |i| *t as usize * 3 + i));
    let first = sides().find(|h| !same[*h]).unwrap_or(region[0] as usize * 3);
    let mut ring = vec![];
    let mut h = first;
    let mut simple = true;
    loop {
        ring.push(start(h));
        simple &= std::mem::replace(&mut stamp[start(h) as usize], id) != id;
        h = next_side(h as u32) as usize;
        while same[h] {
            h = next_side(s.hs[h].pair as u32) as usize;
        }
        if h == first || ring.len() > region.len() + 2 {
            break;
        }
    }
    if simple && ring.len() == sides().filter(|h| !same[*h]).count() {
        return vec![ring];
    }
    // join triangles as long as no polygon touches itself, the longest sides first
    let mut slot: HashMap<u32, u32> = HashMap::with_capacity(region.len());
    region.iter().enumerate().for_each(|(i, t)| { slot.insert(*t, i as u32); });
    let local = |h: usize| slot[&(h as u32 / 3)] * 3 + h as u32 % 3;
    let hs: Vec<usize> = sides().collect();
    let mut next: Vec<u32> = (0..hs.len() as u32).map(next_side).collect();
    let mut prev: Vec<u32> = (0..hs.len() as u32).map(|h| next_side(next_side(h))).collect();
    let mut sets = Sets::new(region.len());
    let mut size = vec![3u32; region.len()];
    let mut any: Vec<u32> = (0..region.len() as u32).map(|i| i * 3).collect();
    // polygons at each vertex
    let mut around: HashMap<u32, Vec<u32>> = HashMap::new();
    for (i, h) in hs.iter().enumerate() {
        around.entry(start(*h)).or_default().push(i as u32 / 3);
    }
    let length = |h: usize| { let (a, b) = (s.ps[s.hs[h].tail], s.ps[s.hs[h].head]); (a - b).length_squared() };
    let mut inner: Vec<(u32, f64)> = hs.iter().enumerate().filter(|(_, h)| same[**h] && **h < s.hs[**h].pair).map(|(i, h)| (i as u32, length(*h))).collect();
    inner.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    for (h, _) in inner {
        let o = local(s.hs[hs[h as usize]].pair);
        let (a, b) = (sets.find(h / 3), sets.find(o / 3));
        if a == b {
            continue;
        }
        // go round the smaller one
        let (small, from) = if size[a as usize] < size[b as usize] { (a, any[a as usize]) } else { (b, any[b as usize]) };
        let big = a + b - small;
        let ends = [start(hs[h as usize]), start(hs[o as usize])];
        let walk = |next: &[u32], f: &mut dyn FnMut(u32) -> bool| {
            let mut x = from;
            loop {
                if !f(start(hs[x as usize])) {
                    return false;
                }
                x = next[x as usize];
                if x == from {
                    return true;
                }
            }
        };
        if !walk(&next, &mut |v| ends.contains(&v) || !around[&v].contains(&big)) {
            continue;
        }
        walk(&next, &mut |v| {
            let list = around.get_mut(&v).unwrap();
            list.retain(|p| *p != small && *p != big);
            list.push(a.min(b));
            true
        });
        ends.iter().for_each(|v| {
            let list = around.get_mut(v).unwrap();
            list.retain(|p| *p != small && *p != big);
            list.push(a.min(b));
        });
        let (hp, hn, op, on) = (prev[h as usize], next[h as usize], prev[o as usize], next[o as usize]);
        next[hp as usize] = on;
        prev[on as usize] = hp;
        next[op as usize] = hn;
        prev[hn as usize] = op;
        sets.join(a, b);
        let root = a.min(b) as usize;
        size[root] = size[a as usize] + size[b as usize] - 2;
        any[root] = hn;
    }
    (0..region.len() as u32)
        .filter(|i| sets.find(*i) == *i)
        .map(|i| {
            let mut ring = vec![];
            let mut x = any[i as usize];
            loop {
                ring.push(start(hs[x as usize]));
                x = next[x as usize];
                if x == any[i as usize] {
                    return ring;
                }
            }
        })
        .collect()
}

/// Run code of `boolmesh`: an empty result is not an error, a crash is.
fn guard(f: impl FnOnce() -> std::result::Result<Solid, String>) -> Result<Option<Solid>> {
    let fail = |why: String| Error::invalid(format!("boolean: these meshes could not be combined ({why}). Move or turn one of them a little, or clean up their geometry first."));
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(Ok(m)) => Ok(Some(m)),
        Ok(Err(e)) if e.starts_with("empty") => Ok(None),
        Ok(Err(e)) => Err(fail(e)),
        Err(_) => Err(fail("internal error".into())),
    }
}
fn apply(a: Option<Solid>, b: Option<Solid>, op: BooleanOp) -> Result<Option<Solid>> {
    use BooleanOp::*;
    match (a, b, op) {
        (Some(a), Some(b), _) => {
            let op = match op {
                Union => OpType::Add,
                Difference => OpType::Subtract,
                Intersect => OpType::Intersect,
            };
            Ok(guard(|| compute_boolean(&a, &b, op))?.map(by_face))
        }
        (a, None, Difference) | (a, None, Union) => Ok(a),
        (None, b, Union) => Ok(b),
        _ => Ok(None),
    }
}
/// Triangles may only be joined with those of the same face.
fn by_face(mut m: Solid) -> Solid {
    for t in 0..m.coplanar.len() {
        m.coplanar[t] = tag_of(&m, t) as i32;
    }
    m
}
fn tag_of(m: &Solid, t: usize) -> u32 {
    let [a, b, c] = [0, 1, 2].map(|i| m.vals[t * 3 + i].0.round());
    if b == c { b as u32 } else { a as u32 }
}

/// Every side of every triangle, sorted so that sides between the same two vertices are together.
struct Sides(Vec<(u64, u32, bool)>);
impl Sides {
    fn new(tris: &[[u32; 3]]) -> Sides {
        let mut list: Vec<(u64, u32, bool)> = Vec::with_capacity(tris.len() * 3);
        for (i, t) in tris.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                list.push(((a.min(b) as u64) << 32 | a.max(b) as u64, (i * 3 + k) as u32, a < b));
            }
        }
        list.par_sort_unstable();
        Sides(list)
    }
    fn runs(&self) -> impl Iterator<Item = &[(u64, u32, bool)]> {
        self.0.chunk_by(|a, b| a.0 == b.0)
    }
    fn closed(&self) -> bool {
        self.runs().all(|r| r.len() == 2 && r[0].2 != r[1].2)
    }
    /// Vertices of sides that do not match.
    fn loose_verts(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.runs().filter(|r| r.len() != 2).flat_map(|r| [(r[0].0 >> 32) as u32, r[0].0 as u32]).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
    /// The side of another triangle that each side is joined to, or `NONE`. Where more than two
    /// meet, those are joined that have solid matter between them.
    fn pair(&self, tris: &[[u32; 3]], pos: &[DVec3]) -> Vec<u32> {
        let mut twin = vec![NONE; tris.len() * 3];
        for r in self.runs() {
            if let [a, b] = r {
                if a.2 != b.2 {
                    twin[a.1 as usize] = b.1;
                    twin[b.1 as usize] = a.1;
                }
            } else if r.len() > 2 {
                let [lo, hi] = [(r[0].0 >> 32) as usize, r[0].0 as u32 as usize];
                let axis = (pos[hi] - pos[lo]).normalize_or(DVec3::Z);
                let plane = fill::Plane::new(axis);
                let mut around: Vec<(f64, bool, u32)> = r
                    .iter()
                    .map(|(_, h, fwd)| {
                        let q = plane.flat(pos[tris[*h as usize / 3][(*h as usize + 2) % 3] as usize] - pos[lo]);
                        (q.y.atan2(q.x), *fwd, *h)
                    })
                    .collect();
                // matter begins behind a backward side and ends at a forward one
                around.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let n = around.len();
                let mut open: Vec<u32> = vec![];
                for i in 0..n * 2 {
                    let (_, fwd, h) = around[i % n];
                    if twin[h as usize] != NONE {
                        continue;
                    }
                    if !fwd {
                        if i < n { open.push(h) }
                    } else if let Some(b) = open.pop() {
                        twin[h as usize] = b;
                        twin[b as usize] = h;
                    }
                }
            }
        }
        twin
    }
}

/// Turn triangles round so that neighbours agree.
fn make_consistent(tris: &mut [[u32; 3]]) {
    let sides = Sides::new(tris);
    if sides.runs().all(|r| r.len() != 2 || r[0].2 != r[1].2) {
        return;
    }
    let mut near: Vec<Vec<(u32, bool)>> = vec![vec![]; tris.len()];
    for r in sides.runs() {
        if let [a, b] = r {
            near[a.1 as usize / 3].push((b.1 / 3, a.2 == b.2));
            near[b.1 as usize / 3].push((a.1 / 3, a.2 == b.2));
        }
    }
    let mut state = vec![0u8; tris.len()];
    for s in 0..tris.len() {
        if state[s] != 0 {
            continue;
        }
        state[s] = 1;
        let mut group = vec![s as u32];
        let mut i = 0;
        while i < group.len() {
            let t = group[i] as usize;
            i += 1;
            for (o, turn) in &near[t] {
                if state[*o as usize] == 0 {
                    state[*o as usize] = if *turn { 3 - state[t] } else { state[t] };
                    group.push(*o);
                }
            }
        }
        // the majority is right
        let turned = group.iter().filter(|t| state[**t as usize] == 2).count();
        let wrong = if turned * 2 > group.len() { 1 } else { 2 };
        group.iter().filter(|t| state[**t as usize] == wrong).for_each(|t| tris[*t as usize].swap(1, 2));
    }
}

fn bits(p: DVec3) -> [u64; 3] {
    // -0 is 0
    (p + 0.0).to_array().map(f64::to_bits)
}
fn next_side(h: u32) -> u32 {
    if h % 3 == 2 { h - 2 } else { h + 1 }
}
fn inside(a: &Shell, b: &Shell) -> bool {
    a.lo.cmpge(b.lo).all() && a.hi.cmple(b.hi).all()
}
/// Groups in which nothing meets anything else. A cavity stays with the shell around it.
fn batches<'s>(shells: &[&'s Shell], meet: &impl Fn(&Shell, &Shell) -> bool) -> Vec<Vec<&'s Shell>> {
    let mut out: Vec<Vec<&Shell>> = vec![];
    for s in shells {
        match out.iter_mut().find(|b| if s.hollow { b.iter().any(|o| !o.hollow && inside(s, o)) } else { !b.iter().any(|o| meet(s, o)) }) {
            Some(b) => b.push(s),
            None => out.push(vec![s]),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carry::measure::*;
    use BooleanOp::*;

    fn at(x: f32, y: f32, z: f32) -> Affine3A {
        Affine3A::from_translation(vec3(x, y, z))
    }
    fn run(a: &Mesh, b: &Mesh, t: Affine3A, op: BooleanOp) -> Mesh {
        let r = boolean(a, &[(b, t)], op).unwrap();
        r.validate().unwrap();
        r
    }
    /// Volumes have to add up and nothing may be open.
    fn all(name: &str, a: &Mesh, b: &Mesh, t: Affine3A, tol: f64) -> [Mesh; 3] {
        let r = [Union, Difference, Intersect].map(|op| run(a, b, t, op));
        let v = r.each_ref().map(volume);
        let (va, vb) = (volume(a), volume(&transformed(b, &t)));
        let e = (v[0] + v[2] - va - vb).abs().max((v[1] - va + v[2]).abs());
        assert!(e < tol, "{name}: {va} {vb} -> {v:?}");
        assert_eq!(r.each_ref().map(open_edges), [0; 3], "{name}");
        r
    }
    #[test]
    fn cubes() {
        let c = prim("cube");
        let turned = |a: f32| Affine3A::from_rotation_z(a);
        let scaled = |x: f32, y: f32, z: f32, t: Vec3| Affine3A::from_scale_rotation_translation(vec3(x, y, z), Quat::IDENTITY, t);
        // name, where, faces of union, difference, intersection
        for (name, t, faces) in [
            ("same", at(0., 0., 0.), [6, 0, 6]),
            ("half", at(1., 0., 0.), [10, 6, 6]),
            ("faces touch", at(2., 0., 0.), [10, 6, 0]),
            ("nearly touching", at(1.9999998, 0., 0.), [10, 6, 0]),
            ("edges touch", at(2., 2., 0.), [12, 6, 0]),
            ("corners touch", at(2., 2., 2.), [12, 6, 0]),
            ("corner out", at(1., 1., 1.), [12, 9, 6]),
            ("inside", scaled(0.5, 0.5, 0.5, Vec3::ZERO), [6, 12, 6]),
            ("far", at(9., 0., 0.), [12, 6, 0]),
            ("almost", at(2e-7, 0., 0.), [6, 0, 6]),
        ] {
            let r = all(name, &c, &c, t, 2e-5);
            assert_eq!(r.each_ref().map(|m| m.face_count()), faces, "{name}");
            if name == "same" { assert_eq!(counts(&r[0]), (8, 12, 6)) }
        }
        // a square hole: two faces with a hole become two polygons each
        let hole = all("hole", &c, &c, scaled(0.5, 0.5, 2.0, Vec3::ZERO), 1e-5);
        assert_eq!(counts(&hole[1]), (16, 28, 12));
        all("turned", &c, &c, turned(0.7853982), 1e-5);
        all("turned in one plane", &c, &c, scaled(1.0, 1.0, 1.0, vec3(0.0, 0.0, 1.0)) * turned(0.3), 1e-5);
    }
    #[test]
    fn rounder_shapes() {
        let names = ["cylinder", "ico_sphere", "uv_sphere", "torus", "cone"];
        let shapes = names.map(prim);
        for (i, a) in shapes.iter().enumerate() {
            for (j, b) in shapes.iter().enumerate() {
                for (k, t) in [at(0.5, 0.3, 0.2), Affine3A::from_rotation_x(1.5707964), Affine3A::from_scale(Vec3::splat(0.7)), Affine3A::IDENTITY].into_iter().enumerate() {
                    all(&format!("{} {} {k}", names[i], names[j]), a, b, t, 3e-5);
                }
            }
        }
    }
    /// Whatever comes out goes in again, with a lot of faces in the same planes.
    #[test]
    fn many_steps() {
        let mut seed = 5u32;
        let mut rnd = |n: u32| { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); ((seed >> 16) % n) as f32 };
        let c = prim("cube");
        let mut now = c.clone();
        for i in 0..40 {
            let t = Affine3A::from_scale_rotation_translation(vec3(1.0 + rnd(3), 1.0 + rnd(3), 1.0 + rnd(3)) * 0.25, Quat::IDENTITY, vec3(rnd(8), rnd(8), rnd(8)) * 0.25 - 1.0);
            now = if i % 3 == 2 { run(&now, &c, t, Difference) } else { let [u, ..] = all(&i.to_string(), &now, &c, t, 2e-4); u };
        }
        assert!(now.face_count() > 40);
        let mut now = prim("uv_sphere");
        for i in 0..30 {
            let t = Affine3A::from_scale_rotation_translation(Vec3::splat(0.3), Quat::from_euler(EulerRot::XYZ, rnd(100), rnd(100), 0.0), vec3(rnd(40), rnd(40), rnd(40)) * 0.05 - 1.0);
            let [_, d, _] = all(&i.to_string(), &now, &c, t, 2e-4);
            now = d;
        }
    }
    /// Several cutters at once, some of which overlap, and shells that overlap in one mesh.
    #[test]
    fn many_cutters() {
        let plate = transformed(&prim("cube"), &Affine3A::from_scale(vec3(10.0, 10.0, 0.5)));
        let drill = Primitive::Cylinder { vertices: 16, radius: 0.5, depth: 4.0, caps: true }.build();
        let list: Vec<(&Mesh, Affine3A)> = (0..64).map(|i| (&drill, at((i % 8) as f32 * 2.0 - 7.0, (i / 8) as f32 * 2.0 - 7.0, 0.0))).collect();
        let r = boolean(&plate, &list, Difference).unwrap();
        r.validate().unwrap();
        let disc = 0.5f64 * 16.0 * 0.25 * (std::f64::consts::TAU / 16.0).sin();
        assert_close(volume(&r), 400.0 - 64.0 * disc, 1e-3, "64 holes");
        assert_eq!((open_edges(&r), r.vert_count()), (0, 8 + 64 * 32));
        let cross = join(&[(&prim("cube"), Affine3A::from_scale(vec3(2.0, 0.2, 0.2))), (&prim("cube"), Affine3A::from_scale(vec3(0.2, 2.0, 0.2)))]);
        let d = run(&prim("cube"), &cross, Affine3A::IDENTITY, Difference);
        assert_close(volume(&d), 8.0 - (0.32 * 2.0 - 0.064), 1e-5, "cross");
        assert_eq!(open_edges(&d), 0);
        let i = run(&prim("cube"), &cross, Affine3A::IDENTITY, Intersect);
        assert_close(volume(&i), 0.32 * 2.0 - 0.064, 1e-5, "cross inside");
        for op in [Union, Difference, Intersect] {
            let m = run(&prim("monkey"), &prim("monkey"), at(0.2, 0.1, 0.3), op);
            assert_eq!(open_edges(&m), 0, "{op:?}");
        }
        assert!(volume(&run(&prim("monkey"), &prim("monkey"), Affine3A::IDENTITY, Difference)).abs() < 1e-4);
        // hollow: a shell inside a shell
        let mut inner = transformed(&prim("cube"), &Affine3A::from_scale(Vec3::splat(0.8)));
        inner = transformed(&inner, &Affine3A::from_scale(vec3(-1.0, 1.0, 1.0)));
        let (n, k): (Vec<Vec3>, Vec<Vec<u32>>) = (inner.positions.to_vec(), inner.faces().map(|f| f.iter().rev().copied().collect()).collect());
        let hollow = join(&[(&Mesh::from_polygons(n, &k, &[]).unwrap(), Affine3A::IDENTITY), (&prim("cube"), Affine3A::IDENTITY)]);
        assert_close(volume(&hollow), 8.0 - 4.096, 1e-5, "hollow");
        let cut = run(&hollow, &prim("cube"), at(1.0, 1.0, 1.0), Difference);
        assert_close(volume(&cut), (8.0 - 4.096) * 7.0 / 8.0, 1e-5, "hollow, cut");
        assert_eq!(open_edges(&cut), 0);
    }
    #[test]
    fn open_meshes() {
        // a plane loses the part inside the cube and stays a plane
        let (grid, cube) = (prim("grid"), prim("cube"));
        let half = Affine3A::from_scale(Vec3::splat(0.5));
        let d = run(&grid, &cube, half, Difference);
        assert_close(area(&d), 3.0, 1e-5, "grid - cube");
        assert!(d.positions.iter().all(|p| p.z == 0.0));
        assert_close(area(&run(&grid, &cube, half, Intersect)), 1.0, 1e-5, "grid & cube");
        // a plane cuts like a half space: what lies behind it goes
        let plane = Primitive::Plane { size: 6.0 }.build();
        for (op, z) in [(Difference, 1.0), (Intersect, -1.0)] {
            let r = run(&cube, &plane, at(0.0, 0.0, 0.5), op);
            assert_close(volume(&r), if z > 0.0 { 2.0 } else { 6.0 }, 1e-5, "cube cut by a plane");
            assert_eq!((counts(&r), open_edges(&r)), ((8, 12, 6), 0), "{op:?}");
        }
        assert_close(volume(&run(&cube, &plane, at(0.0, 0.0, 3.0), Difference)), 0.0, 1e-9, "all behind");
        assert_close(volume(&run(&cube, &plane, at(0.0, 0.0, -3.0), Difference)), 8.0, 1e-9, "all in front");
        // tubes without lids
        let tube = Primitive::Cylinder { vertices: 32, radius: 0.5, depth: 4.0, caps: false }.build();
        let r = run(&cube, &tube, Affine3A::IDENTITY, Difference);
        assert_eq!(open_edges(&r), 0);
        assert_close(volume(&r), 8.0 - 16.0 * 0.25 * (std::f64::consts::TAU / 32.0).sin() * 2.0, 1e-4, "tube hole");
        let r = run(&tube, &cube, Affine3A::IDENTITY, Difference);
        assert_eq!((r.face_count(), open_edges(&r)), (66, 64), "a tube in two parts, closed where it was cut");
        // a box without a lid, half in: closed where it enters
        let mut f: Vec<Vec<u32>> = cube.faces().map(|f| f.to_vec()).collect();
        f.retain(|f| !f.iter().all(|v| cube.positions[*v as usize].z > 0.0));
        let cup = Mesh::from_polygons(cube.positions.to_vec(), &f, &[]).unwrap();
        let r = run(&cube, &cup, at(0.0, 0.0, -1.5), Difference);
        assert_eq!(open_edges(&r), 0);
        assert_close(volume(&r), 6.0, 1e-5, "box without a lid");
    }
    #[test]
    fn data_is_kept() {
        let mut a = prim("cube");
        a.materials = vec![Some("Red".into()), Some("Blue".into())];
        a.face_material = vec![0, 1, 0, 1, 0, 1].into();
        a.vertex_groups = vec!["G".into()];
        a.deform = Deform::from_rows(&(0..8).map(|v| vec![VertWeight { group: 0, weight: (a.positions[v].x + 1.0) / 2.0 }]).collect::<Vec<_>>());
        a.edge_crease = vec![0.75; 12].into();
        a.edge_seam = vec![1; 12].into();
        a.shape_keys = vec![ShapeKey { name: "Basis".into(), positions: a.positions.clone() }, ShapeKey { name: "Up".into(), positions: a.positions.iter().map(|p| *p + Vec3::Z).collect() }];
        let mut b = Primitive::Cylinder { vertices: 32, radius: 0.5, depth: 3.0, caps: true }.build();
        b.set_smooth_by_angle(0.7);
        b.materials = vec![Some("Green".into())];
        let r = run(&a, &b, at(0.0, 0.3, 0.0), Difference);
        assert_eq!(r.materials, [Some("Red".into()), Some("Blue".into()), Some("Green".into())]);
        let green: Vec<usize> = (0..r.face_count()).filter(|f| r.material_of(*f) == 2).collect();
        assert_eq!(green.len(), 32, "the wall of the hole");
        assert!(green.iter().all(|f| r.is_smooth(*f)) && !r.is_smooth(0));
        for v in 0..r.vert_count() {
            let p = r.positions[v];
            if p.x.abs() == 1.0 || p.y.abs() == 1.0 {
                assert_eq!(r.shape_keys[1].positions[v], p + Vec3::Z);
            }
        }
        // the long sides are the old ones and nothing else
        assert_eq!(r.edge_seam.iter().filter(|s| **s == 1).count(), 12);
        assert_eq!(r.edge_crease.iter().filter(|s| **s == 0.75).count(), 12);
        // UVs of the top still follow the position
        for f in 0..r.face_count() {
            let c = r.face_range(f);
            assert!(r.uv_maps[0].data[c].iter().all(|u| u.min_element() >= -1e-4 && u.max_element() <= 1.0001));
        }
        let half = run(&a, &prim("cube"), at(1.0, 0.0, 0.0), Difference);
        assert!((0..half.vert_count()).all(|v| (half.deform.weight(v, 0) - (half.positions[v].x + 1.0) / 2.0).abs() < 1e-5));
    }
    #[test]
    fn odd_input() {
        let c = prim("cube");
        let empty = Mesh::default();
        assert_eq!(boolean(&c, &[(&empty, Affine3A::IDENTITY)], Difference).unwrap().face_count(), 6);
        assert_eq!(boolean(&empty, &[(&c, Affine3A::IDENTITY)], Union).unwrap().face_count(), 6);
        assert_eq!(boolean(&c, &[(&empty, Affine3A::IDENTITY)], Intersect).unwrap().face_count(), 0);
        // inside out
        let out = Mesh::from_polygons(c.positions.to_vec(), &c.faces().map(|f| f.iter().rev().copied().collect::<Vec<_>>()).collect::<Vec<_>>(), &[]).unwrap();
        assert_close(volume(&run(&c, &out, at(1.0, 0.0, 0.0), Difference)), 4.0, 1e-5, "cutter inside out");
        // flat, doubled and tangled geometry must not crash
        let flat = Affine3A::from_scale(vec3(1.0, 1.0, 0.0));
        let _ = boolean(&c, &[(&c, flat)], Difference).map(|m| m.validate().unwrap());
        let twice = join(&[(&c, Affine3A::IDENTITY), (&c, Affine3A::IDENTITY)]);
        let r = run(&twice, &c, at(1.0, 1.0, 1.0), Difference);
        assert_close(volume(&r), 7.0, 1e-5, "double");
        // two cubes joined along an edge that both use
        let mut p = c.positions.to_vec();
        p.extend(c.positions.iter().map(|q| *q + vec3(2.0, 2.0, 0.0)));
        let same: Vec<u32> = (0..16).map(|i| (0..i).find(|j| p[*j as usize].distance(p[i as usize]) < 1e-6).unwrap_or(i)).collect();
        let faces: Vec<Vec<u32>> = c.faces().map(|f| f.to_vec()).chain(c.faces().map(|f| f.iter().map(|v| same[*v as usize + 8]).collect())).collect();
        let two = Mesh::from_polygons(p, &faces, &[]).unwrap();
        assert_close(volume(&run(&two, &c, at(1.0, 1.0, 1.0), Difference)), 16.0 - 2.0, 1e-5, "shared edge");
    }
}
