//! Modifiers that build new geometry, except the big ones that have files of their own.

use crate::carry::*;
use crate::modifiers::{ModifierContext, deform::PointGrid};
use crate::{curve::Path, fill};
use genga_core::*;
use std::collections::HashMap;
use std::f32::consts::TAU;

/// Results larger than this are cut short instead of eating all memory.
pub(crate) const MAX_VERTS: usize = 40_000_000;

// ---------------------------------------------------------------- mirror

pub(super) struct Mirror<'a> {
    pub axes: [bool; 3],
    pub bisect: [bool; 3],
    pub flip: [bool; 3],
    pub merge: Option<f32>,
    pub flip_uv: [bool; 2],
    pub object: Option<&'a str>,
}
impl Mirror<'_> {
    pub fn run(&self, m: &Mesh, cx: &ModifierContext) -> Mesh {
        let space = match self.object {
            None => Affine3A::IDENTITY,
            Some(o) => match cx.scene.matrix_world(o) {
                Some(w) => w.inverse() * cx.matrix_world,
                None => return m.clone(),
            },
        };
        let back = space.inverse();
        if !space.is_finite() || !back.is_finite() {
            return m.clone();
        }
        let mut out = Mesh { primitive: None, ..m.clone() };
        for a in 0..3 {
            if self.axes[a] {
                out = self.one(&out, a, &space, &back);
            }
        }
        out
    }
    fn one(&self, m: &Mesh, axis: usize, space: &Affine3A, back: &Affine3A) -> Mesh {
        let mut s = Vec3::ONE;
        s[axis] = -1.0;
        let reflect = *back * Affine3A::from_scale(s) * *space;
        let origin = back.transform_point3(Vec3::ZERO);
        let normal = Mat3::from(space.matrix3).transpose() * [Vec3::X, Vec3::Y, Vec3::Z][axis];
        let cut;
        let m = if self.bisect[axis] {
            cut = keep_side(m, origin, if self.flip[axis] { -normal } else { normal });
            &cut
        } else {
            m
        };
        let n = m.vert_count();
        let mut b = Build::with_capacity(m, n * 2, m.face_count() * 2, m.corner_count() * 2);
        b.copy_all(Mat3::IDENTITY, false, |p| p);
        b.copy_all(Mat3::from(reflect.matrix3), true, |p| reflect.transform_point3(p));
        if let Some(limit) = self.merge {
            let mut to: Vec<u32> = (0..2 * n as u32).collect();
            for v in 0..n {
                if b.pos[v].distance(b.pos[v + n]) <= limit {
                    to[v + n] = v as u32;
                    b.pos[v] = (b.pos[v] + b.pos[v + n]) * 0.5;
                }
            }
            b.merge(&to);
        }
        // merging never touches the first copy, so the second one starts right after it
        let mut out = b.finish();
        self.swap_groups(&mut out, n);
        if self.flip_uv != [false; 2] {
            for u in &mut out.uv_maps {
                for t in &mut u.data.make_mut()[m.corner_count()..] {
                    if self.flip_uv[0] {
                        t.x = 1.0 - t.x;
                    }
                    if self.flip_uv[1] {
                        t.y = 1.0 - t.y;
                    }
                }
            }
        }
        out
    }
    /// Vertices from `first` on belong to the other side: Arm.L becomes Arm.R there.
    fn swap_groups(&self, m: &mut Mesh, first: usize) {
        if m.deform.is_empty() {
            return;
        }
        let map: Vec<u32> = m.vertex_groups.iter().enumerate().map(|(i, g)| other_side(g).and_then(|o| m.vertex_groups.iter().position(|x| *x == o)).unwrap_or(i) as u32).collect();
        if map.iter().enumerate().all(|(i, x)| i as u32 == *x) {
            return;
        }
        let start = m.deform.offsets[first] as usize;
        for w in &mut m.deform.weights.make_mut()[start..] {
            w.group = map[w.group as usize];
        }
    }
}
/// "Arm.L" -> "Arm.R", "LeftHand" -> "RightHand", "leg_r.001" -> "leg_l.001"; `None` when the name
/// has no side.
pub fn other_side(name: &str) -> Option<String> {
    let stem = match name.rsplit_once('.') {
        Some((s, n)) if n.len() >= 3 && n.bytes().all(|b| b.is_ascii_digit()) => s,
        _ => name,
    };
    let number = &name[stem.len()..];
    let swap = |c: char| Some(match c { 'L' => 'R', 'R' => 'L', 'l' => 'r', 'r' => 'l', _ => return None });
    let is_sep = |c: char| matches!(c, '.' | '_' | '-' | ' ');
    let chars: Vec<char> = stem.chars().collect();
    let n = chars.len();
    if n >= 3 && is_sep(chars[n - 2]) {
        if let Some(c) = swap(chars[n - 1]) {
            let head: String = chars[..n - 1].iter().collect();
            return Some(format!("{head}{c}{number}"));
        }
    }
    if n >= 3 && is_sep(chars[1]) {
        if let Some(c) = swap(chars[0]) {
            let tail: String = chars[1..].iter().collect();
            return Some(format!("{c}{tail}{number}"));
        }
    }
    for (a, b) in [("Left", "Right"), ("left", "right"), ("LEFT", "RIGHT"), ("Right", "Left"), ("right", "left"), ("RIGHT", "LEFT")] {
        // a whole word: at one end, or before a capital or separator ("mixamorig:LeftArm")
        if let Some(i) = stem.find(a) {
            let (before, after) = (stem[..i].chars().last(), stem[i + a.len()..].chars().next());
            let starts = before.is_none_or(|c| !c.is_alphabetic() || (c.is_lowercase() && a.starts_with(char::is_uppercase)));
            let ends = after.is_none_or(|c| !c.is_lowercase());
            if starts && ends {
                return Some(format!("{}{b}{}{number}", &stem[..i], &stem[i + a.len()..]));
            }
        }
    }
    None
}

/// The part of a mesh on the side `normal` points to. Cut faces stay open along the plane.
pub(crate) fn keep_side(m: &Mesh, point: Vec3, normal: Vec3) -> Mesh {
    let normal = normal.normalize_or(Vec3::X);
    let eps = 1e-6 * m.bounds().size().max_element().max(1e-6);
    let dist: Vec<f32> = m.positions.iter().map(|p| { let d = (*p - point).dot(normal); if d.abs() < eps { 0.0 } else { d } }).collect();
    if dist.iter().all(|d| *d >= 0.0) {
        return m.clone();
    }
    let mut b = Build::new(m);
    let mut new = vec![NONE; m.vert_count()];
    for v in 0..m.vert_count() {
        if dist[v] >= 0.0 {
            new[v] = b.vert(m.positions[v], v as u32);
        }
    }
    let mut on_edge = vec![NONE; m.edge_count()];
    let mut used = vec![false; m.edge_count()];
    let mut crossing = |b: &mut Build, e: u32| -> (u32, f32) {
        let [p, q] = m.edges[e as usize];
        let t = dist[p as usize] / (dist[p as usize] - dist[q as usize]);
        if on_edge[e as usize] == NONE {
            on_edge[e as usize] = b.vert_mix(m.positions[p as usize].lerp(m.positions[q as usize], t), &[(p, 1.0 - t), (q, t)]);
        }
        (on_edge[e as usize], t)
    };
    struct Node {
        vert: u32,
        side: f32,
        from: Vec<(u32, f32)>,
        edge: u32,
    }
    for f in 0..m.face_count() {
        let r = m.face_range(f);
        m.corner_edges[r.clone()].iter().for_each(|e| used[*e as usize] = true);
        if r.clone().all(|c| dist[m.corner_verts[c] as usize] >= 0.0) {
            for c in r {
                b.corner(new[m.corner_verts[c] as usize], c as u32, m.corner_edges[c]);
            }
            b.end_face(f as u32);
            continue;
        }
        let mut nodes: Vec<Node> = vec![];
        for c in r.clone() {
            let n = if c + 1 == r.end { r.start } else { c + 1 };
            let (v, w, e) = (m.corner_verts[c], m.corner_verts[n], m.corner_edges[c]);
            nodes.push(Node { vert: new[v as usize], side: dist[v as usize], from: vec![(c as u32, 1.0)], edge: e });
            if dist[v as usize] * dist[w as usize] < 0.0 {
                let (x, t) = crossing(&mut b, e);
                let t = if m.edges[e as usize][0] == v { t } else { 1.0 - t };
                nodes.push(Node { vert: x, side: 0.0, from: vec![(c as u32, 1.0 - t), (n as u32, t)], edge: e });
            }
        }
        // runs on the good side, each from one crossing to the next
        let k = nodes.len();
        let Some(start) = (0..k).find(|i| nodes[*i].side < 0.0) else { continue };
        let mut runs: Vec<Vec<usize>> = vec![];
        let mut run: Vec<usize> = vec![];
        for i in 1..=k {
            let j = (start + i) % k;
            if nodes[j].side >= 0.0 {
                run.push(j);
            } else if !run.is_empty() {
                runs.push(std::mem::take(&mut run));
            }
        }
        runs.retain(|r| r.iter().any(|i| nodes[*i].side > 0.0));
        // join the ends pairwise along the cut line
        let line = m.face_normal_raw(f).cross(normal);
        let along = |i: usize, b: &Build| b.pos[nodes[i].vert as usize].dot(line);
        let mut ends: Vec<(f32, usize, bool)> = runs.iter().enumerate().flat_map(|(i, r)| [(along(r[0], &b), i, true), (along(r[r.len() - 1], &b), i, false)]).collect();
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut next_run = vec![usize::MAX; runs.len()];
        for p in ends.chunks(2) {
            if let [a, c] = p {
                match (a.2, c.2) {
                    (true, false) => next_run[c.1] = a.1,
                    (false, true) => next_run[a.1] = c.1,
                    _ => {}
                }
            }
        }
        let mut done = vec![false; runs.len()];
        for i in 0..runs.len() {
            let mut j = i;
            while j < runs.len() && !done[j] {
                done[j] = true;
                for (pos, x) in runs[j].iter().enumerate() {
                    let last = pos + 1 == runs[j].len();
                    b.corner_mix(nodes[*x].vert, &nodes[*x].from, if last { NONE } else { nodes[*x].edge });
                }
                j = next_run[j];
            }
            if b.corner_verts.len() > *b.offsets.last().unwrap() as usize {
                b.end_face(f as u32);
            }
        }
    }
    for (i, e) in m.edges.iter().enumerate() {
        if used[i] {
            continue;
        }
        let (a, c) = (dist[e[0] as usize], dist[e[1] as usize]);
        if a >= 0.0 && c >= 0.0 {
            b.edges.push((e.map(|v| new[v as usize]), i as u32));
        } else if a * c < 0.0 {
            let (x, _) = crossing(&mut b, i as u32);
            b.edges.push(([new[e[if a > 0.0 { 0 } else { 1 }] as usize], x], i as u32));
        }
    }
    drop_unused(b, m)
}
/// Remove vertices that lost all their faces and edges (but keep those that never had any).
fn drop_unused(mut b: Build, m: &Mesh) -> Mesh {
    let mut had = vec![false; m.vert_count()];
    m.edges.iter().flatten().for_each(|v| had[*v as usize] = true);
    let mut used = vec![false; b.pos.len()];
    b.corner_verts.iter().chain(b.edges.iter().flat_map(|e| &e.0)).for_each(|v| used[*v as usize] = true);
    let keep: Vec<bool> = (0..b.pos.len()).map(|v| used[v] || b.verts.row(v).all(|(s, _)| !had[s as usize])).collect();
    if keep.iter().all(|k| *k) {
        return b.finish();
    }
    let mut new = vec![NONE; b.pos.len()];
    let mut verts = Sources::default();
    let mut pos = vec![];
    for v in 0..b.pos.len() {
        if keep[v] {
            new[v] = pos.len() as u32;
            pos.push(b.pos[v]);
            verts.mix(&b.verts.row(v).collect::<Vec<_>>());
        }
    }
    b.corner_verts.iter_mut().for_each(|v| *v = new[*v as usize]);
    b.edges.iter_mut().for_each(|e| e.0 = e.0.map(|v| new[v as usize]));
    b.pos = pos;
    b.verts = verts;
    b.finish()
}

// ---------------------------------------------------------------- array

pub(super) struct Array<'a> {
    pub fit: ArrayFit,
    pub count: u32,
    pub length: f32,
    pub curve: Option<&'a str>,
    pub relative: Option<Vec3>,
    pub constant: Option<Vec3>,
    pub object: Option<&'a str>,
    pub merge: Option<f32>,
}
impl Array<'_> {
    pub fn run(&self, m: &Mesh, cx: &ModifierContext) -> Mesh {
        if m.positions.is_empty() {
            return m.clone();
        }
        let mut step = Affine3A::from_translation(self.constant.unwrap_or(Vec3::ZERO) + self.relative.map_or(Vec3::ZERO, |r| r * m.bounds().size()));
        if let Some(o) = self.object.and_then(|o| cx.scene.matrix_world(o)) {
            step = step * (cx.matrix_world.inverse() * o);
        }
        if !step.is_finite() {
            return m.clone();
        }
        let gap = Vec3::from(step.translation).length();
        let fit = |len: f32| if gap > 1e-6 { ((len + 1e-6) / gap) as u32 + 1 } else { 1 };
        let count = match self.fit {
            ArrayFit::FixedCount => self.count,
            ArrayFit::FitLength => fit(self.length),
            ArrayFit::FitCurve => self.curve.and_then(|c| cx.scene.curve(c)).map_or(1, |c| fit(Path::of(&c, 0).length())),
        };
        let n = m.vert_count();
        let count = (count.max(1) as usize).min((MAX_VERTS / n).max(1));
        let mut b = Build::with_capacity(m, n * count, m.face_count() * count, m.corner_count() * count);
        let mut at = Affine3A::IDENTITY;
        for i in 0..count {
            let t = at;
            b.copy_all(Mat3::from(t.matrix3), t.matrix3.determinant() < 0.0, |p| if i == 0 { p } else { t.transform_point3(p) });
            at = step * at;
        }
        if let (Some(limit), true) = (self.merge, count > 1) {
            // copies follow each other the same way everywhere: match one pair, use it for all
            let tree = PointGrid::new(&m.positions);
            let pairs: Vec<(usize, u32)> = (0..n).filter_map(|v| Some((v, tree.nearest_within(b.pos[n + v], limit)?))).collect();
            let mut to: Vec<u32> = (0..b.pos.len() as u32).collect();
            for i in 1..count {
                for (v, u) in &pairs {
                    to[i * n + v] = ((i - 1) * n) as u32 + u;
                }
            }
            b.merge(&to);
        }
        b.finish()
    }
}

// ---------------------------------------------------------------- solidify, wireframe

pub(super) struct Solidify<'a> {
    pub thickness: f32,
    pub offset: f32,
    pub even: bool,
    pub rim: bool,
    pub rim_only: bool,
    pub flip: bool,
    pub material_offset: i32,
    pub group: &'a str,
}
/// Per vertex: the step that moves every face at the vertex by 1 along its normal (as well as one
/// step can), or simply the vertex normal.
pub(crate) fn offset_directions(m: &Mesh, even: bool) -> Vec<Vec3> {
    let vn = m.vert_normals();
    if !even {
        return vn;
    }
    let fnrm = m.face_normals();
    let faces = corner_faces(m);
    let vc = vert_corners(m);
    (0..m.vert_count())
        .map(|v| {
            let c = vc.of(v);
            let n = vn[v];
            if c.is_empty() {
                return n;
            }
            let normals: Vec<Vec3> = c.iter().map(|c| fnrm[faces[*c as usize] as usize]).collect();
            // start from the average, then project onto one plane after the other
            let mean = normals.iter().map(|f| f.dot(n)).sum::<f32>() / normals.len() as f32;
            let mut d = n / mean.max(0.2);
            for _ in 0..24 {
                let mut worst = 0.0f32;
                for f in &normals {
                    let miss = 1.0 - d.dot(*f);
                    worst = worst.max(miss.abs());
                    d += *f * miss;
                }
                if worst < 1e-5 {
                    break;
                }
            }
            if d.length() > 5.0 { d.normalize() * 5.0 } else { d }
        })
        .collect()
}
impl Solidify<'_> {
    pub fn run(&self, m: &Mesh) -> Mesh {
        if m.face_count() == 0 || self.thickness == 0.0 {
            return m.clone();
        }
        let n = m.vert_count();
        let dir = offset_directions(m, self.even);
        let weight = group_weights(m, self.group);
        let t = |v: usize| self.thickness * weight.as_ref().map_or(1.0, |w| w[v]);
        let (outer, inner) = ((self.offset + 1.0) * 0.5, (self.offset - 1.0) * 0.5);
        let invert = self.thickness < 0.0;
        let mut b = Build::with_capacity(m, 2 * n, 2 * m.face_count(), 2 * m.corner_count());
        for v in 0..n {
            b.vert(m.positions[v] + dir[v] * t(v) * outer, v as u32);
        }
        for v in 0..n {
            b.vert(m.positions[v] + dir[v] * t(v) * inner, v as u32);
        }
        let turn = self.flip != invert;
        for (i, e) in m.edges.iter().enumerate() {
            b.edges.push((*e, i as u32));
        }
        for f in 0..m.face_count() {
            b.copy_face(f, 0, turn);
        }
        let second = b.faces.len();
        if !self.rim_only {
            // custom normals point the other way inside
            b.turn_normals(Mat3::from_diagonal(Vec3::splat(-1.0)));
            for f in 0..m.face_count() {
                b.copy_face(f, n as u32, !turn);
            }
        }
        let rim = b.faces.len();
        let mut rim_edges = vec![];
        if self.rim || self.rim_only {
            b.turn_normals(Mat3::ZERO);
            let ec = edge_corners(m);
            for e in 0..m.edge_count() {
                let c = ec.of(e);
                if c.len() != 1 {
                    continue;
                }
                let c = c[0];
                let [x, y] = m.edges[e];
                let (from, to) = if m.corner_verts[c as usize] == x { (x, y) } else { (y, x) };
                let face = m.face_offsets.partition_point(|o| *o <= c) as u32 - 1;
                let c2 = next_corner(m, face, c);
                rim_edges.push([from, to]);
                let quad = [(to, c2, e as u32), (from, c, NONE), (from + n as u32, c, e as u32), (to + n as u32, c2, NONE)];
                let mut add = |q: (u32, u32, u32)| b.corner(q.0, q.1, q.2);
                if turn {
                    // corner k's edge runs to k + 1: shift the flags when walking backwards
                    [(quad[3], quad[2].2), (quad[2], quad[1].2), (quad[1], quad[0].2), (quad[0], quad[3].2)].into_iter().for_each(|(q, e)| add((q.0, q.1, e)));
                } else {
                    quad.into_iter().for_each(&mut add);
                }
                b.end_face(face);
            }
        }
        if self.rim_only {
            // the inner copy only exists along the rim
            let mut used = vec![false; n];
            rim_edges.iter().flatten().for_each(|v| used[*v as usize] = true);
            let mut new: Vec<u32> = (0..n as u32).collect();
            let mut keep = vec![];
            for v in 0..n {
                new.push(if used[v] { keep.push(v); (n + keep.len() - 1) as u32 } else { NONE });
            }
            b.pos = b.pos[..n].iter().copied().chain(keep.iter().map(|v| b.pos[n + v])).collect();
            b.verts = Sources::from_ids((0..n as u32).chain(keep.iter().map(|v| *v as u32)).collect());
            b.corner_verts.iter_mut().for_each(|v| *v = new[*v as usize]);
        }
        let (slots, offset) = (m.materials.len().max(1) as i32, self.material_offset);
        b.finish_with(|out| {
            if offset != 0 {
                let mut mat: Vec<u32> = (0..out.face_count()).map(|f| out.material_of(f)).collect();
                mat[second..rim].iter_mut().for_each(|s| *s = (*s as i32 + offset).clamp(0, slots - 1) as u32);
                out.face_material = mat.into();
            }
        })
    }
}

pub(super) fn wireframe(m: &Mesh, thickness: f32, replace: bool, boundary: bool) -> Mesh {
    if m.face_count() == 0 {
        return m.clone();
    }
    let half = thickness * 0.5;
    let vn = m.vert_normals();
    let fnrm = m.face_normals();
    let faces = corner_faces(m);
    let ec = edge_corners(m);
    let mut b = Build::with_capacity(m, m.vert_count() * 2 + m.corner_count(), m.corner_count() * 2, m.corner_count() * 8);
    if !replace {
        b.copy_all(Mat3::IDENTITY, false, |p| p);
    }
    b.turn_normals(Mat3::ZERO);
    let base = b.pos.len() as u32;
    for v in 0..m.vert_count() {
        b.vert(m.positions[v] - vn[v] * half, v as u32);
        b.vert(m.positions[v] + vn[v] * half, v as u32);
    }
    // one point inside every face corner, at half the thickness from both edges
    let inset = |c: u32| -> Vec3 {
        let f = faces[c as usize];
        let (p, n) = (m.positions[m.corner_verts[c as usize] as usize], fnrm[f as usize]);
        let a = (m.positions[m.corner_verts[prev_corner(m, f, c) as usize] as usize] - p).normalize_or_zero();
        let d = (m.positions[m.corner_verts[next_corner(m, f, c) as usize] as usize] - p).normalize_or_zero();
        let sin = d.cross(a).dot(n);
        // d x a > 0 at convex corners; at straight ones step sideways
        if sin.abs() < 0.1 { p + n.cross(d) * half } else { p + (a + d) * (half / sin) }
    };
    let first = b.pos.len() as u32;
    for c in 0..m.corner_count() as u32 {
        b.vert(inset(c), m.corner_verts[c as usize]);
    }
    let quad = |b: &mut Build, q: [(u32, u32); 4], edge: u32, face: u32| {
        for (i, (v, c)) in q.into_iter().enumerate() {
            b.corner(v, c, if i == 2 { edge } else { NONE });
        }
        b.end_face(face);
    };
    for c in 0..m.corner_count() as u32 {
        let e = m.corner_edges[c as usize];
        let f = faces[c as usize];
        let n = next_corner(m, f, c);
        let (v, w) = (base + 2 * m.corner_verts[c as usize], base + 2 * m.corner_verts[n as usize]);
        quad(&mut b, [(first + c, c), (first + n, n), (w, n), (v, c)], e, f);
        quad(&mut b, [(first + n, n), (first + c, c), (v + 1, c), (w + 1, n)], e, f);
    }
    if boundary {
        // close the struts along open borders with points outside the surface
        let border: Vec<u32> = (0..m.edge_count()).filter(|e| ec.of(*e).len() == 1).map(|e| ec.of(e)[0]).collect();
        let (mut starts, mut ends): (HashMap<u32, u32>, HashMap<u32, u32>) = Default::default();
        for &c in &border {
            starts.insert(m.corner_verts[c as usize], c);
            ends.insert(m.corner_verts[next_corner(m, faces[c as usize], c) as usize], c);
        }
        let mut outset: HashMap<u32, u32> = HashMap::new();
        let mut point = |b: &mut Build, v: u32| -> u32 {
            *outset.entry(v).or_insert_with(|| {
                let p = m.positions[v as usize];
                let side = |c: Option<&u32>| c.map(|&c| {
                    let f = faces[c as usize];
                    let d = (m.positions[m.corner_verts[next_corner(m, f, c) as usize] as usize] - m.positions[m.corner_verts[c as usize] as usize]).normalize_or_zero();
                    d.cross(fnrm[f as usize])
                });
                let o = match (side(starts.get(&v)), side(ends.get(&v))) {
                    (Some(a), Some(c)) => { let s = a + c; s / (1.0 + a.dot(c)).max(0.2) }
                    (Some(a), None) | (None, Some(a)) => a,
                    _ => Vec3::ZERO,
                };
                b.vert(p + o * half, v)
            })
        };
        for &c in &border {
            let f = faces[c as usize];
            let n = next_corner(m, f, c);
            let (x, y) = (m.corner_verts[c as usize], m.corner_verts[n as usize]);
            let (ox, oy) = (point(&mut b, x), point(&mut b, y));
            let (v, w) = (base + 2 * x, base + 2 * y);
            quad(&mut b, [(oy, n), (ox, c), (v, c), (w, n)], NONE, f);
            quad(&mut b, [(ox, c), (oy, n), (w + 1, n), (v + 1, c)], NONE, f);
        }
    }
    b.finish()
}

// ---------------------------------------------------------------- screw

pub(super) struct Screw {
    pub angle: f32,
    pub offset: f32,
    pub iterations: u32,
    pub steps: u32,
    pub axis: Axis,
    pub merge: bool,
}
impl Screw {
    pub fn run(&self, m: &Mesh) -> Mesh {
        if m.edges.is_empty() || !self.angle.is_finite() || !self.offset.is_finite() {
            return m.clone();
        }
        // inside a filled profile nothing is spun: only its outline
        let (ec, faces) = (edge_corners(m), corner_faces(m));
        let edges: Vec<u32> = (0..m.edge_count() as u32).filter(|e| ec.of(*e as usize).len() != 2).collect();
        if edges.is_empty() {
            return m.clone();
        }
        let full = self.offset == 0.0 && (self.angle.abs() - TAU).abs() < 1e-4;
        let steps = self.steps.clamp(1, 100_000) * if full { 1 } else { self.iterations.clamp(1, 10_000) };
        let steps = (steps as usize).min((MAX_VERTS / m.vert_count()).max(2)) as u32;
        let per = self.steps.max(1) as f32;
        let closed = full && steps >= 3;
        let rows = if closed { steps } else { steps + 1 };
        let (a, u, v) = (self.axis.index(), (self.axis.index() + 1) % 3, (self.axis.index() + 2) % 3);
        let turn = |k: u32, p: Vec3| {
            let (s, c) = (self.angle * k as f32 / per).sin_cos();
            let mut q = p;
            q[u] = p[u] * c - p[v] * s;
            q[v] = p[u] * s + p[v] * c;
            q[a] += self.offset * k as f32 / per;
            q
        };
        let rim = m.bounds().size().max_element().max(1e-9);
        let on_axis: Vec<bool> = m.positions.iter().map(|p| vec2(p[u], p[v]).length() < if self.merge { 0.01 } else { 1e-6 * rim }).collect();

        // Edges that belong together get matching directions: the outline of a filled part follows
        // its faces, a wire runs head to tail. Then the surface is pointed outwards.
        let mut dir = vec![false; edges.len()]; // true: against the stored direction
        let mut groups: Vec<Vec<usize>> = vec![];
        let part = face_parts(m);
        let mut of_part: HashMap<u32, usize> = HashMap::new();
        let ve = Rows::new(m.vert_count(), || edges.iter().enumerate().flat_map(|(i, e)| m.edges[*e as usize].map(|v| (v, i as u32))));
        let mut done = vec![false; edges.len()];
        for s in 0..edges.len() {
            if let Some(&c) = ec.of(edges[s] as usize).first() {
                dir[s] = m.corner_verts[c as usize] != m.edges[edges[s] as usize][0];
                done[s] = true;
                let g = *of_part.entry(part[faces[c as usize] as usize]).or_insert_with(|| { groups.push(vec![]); groups.len() - 1 });
                groups[g].push(s);
            }
        }
        for s in 0..edges.len() {
            if done[s] {
                continue;
            }
            done[s] = true;
            let (mut chain, mut i) = (vec![s], 0);
            while i < chain.len() {
                let e = chain[i];
                i += 1;
                let [x, y] = m.edges[edges[e] as usize];
                for (end, is_head) in [(x, dir[e]), (y, !dir[e])] {
                    if ve.of(end as usize).len() != 2 {
                        continue;
                    }
                    for &o in ve.of(end as usize) {
                        if !done[o as usize] {
                            // continue head to tail
                            done[o as usize] = true;
                            dir[o as usize] = (m.edges[edges[o as usize] as usize][0] == end) != is_head;
                            chain.push(o as usize);
                        }
                    }
                }
            }
            groups.push(chain);
        }
        let mut along = vec![[0.0f32; 2]; edges.len()];
        let mut flipped = vec![false; groups.len()];
        for (g, group) in groups.iter().enumerate() {
            let (mut out, mut dist) = (0.0, 0.0);
            for &e in group {
                let [x, y] = m.edges[edges[e] as usize].map(|v| m.positions[v as usize]);
                let (x, y) = if dir[e] { (y, x) } else { (x, y) };
                let (rx, ry) = (vec2(x[u], x[v]).length(), vec2(y[u], y[v]).length());
                // in the (radius, height) half plane: moving up means facing out; a flat disc faces up
                out += (y[a] - x[a]) * (rx + ry) * 0.5 + 1e-3 * (rx - ry);
                along[e] = [dist, dist + x.distance(y)];
                dist += x.distance(y);
            }
            flipped[g] = (out < 0.0) != (self.angle < 0.0);
            for &e in group {
                dir[e] ^= flipped[g];
                along[e] = along[e].map(|d| d / dist.max(1e-9));
            }
        }

        let n = m.vert_count() as u32;
        let mut b = Build::with_capacity(m, (n * rows) as usize, edges.len() * steps as usize, edges.len() * steps as usize * 4);
        let mut at = vec![NONE; (n * rows) as usize];
        for k in 0..rows {
            for i in 0..n {
                let first = on_axis[i as usize] && k > 0 && self.offset == 0.0;
                at[(k * n + i) as usize] = if first { at[i as usize] } else { b.vert(turn(k, m.positions[i as usize]), i) };
            }
        }
        let mut uv = vec![];
        for k in 0..steps {
            let (r0, r1) = (k * n, (k + 1) % rows * n);
            let (u0, u1) = (k as f32 / steps as f32, (k + 1) as f32 / steps as f32);
            for (i, &e) in edges.iter().enumerate() {
                let [x, y] = m.edges[e as usize];
                let [v0, v1] = along[i];
                let ((x, v0), (y, v1)) = if dir[i] { ((y, v1), (x, v0)) } else { ((x, v0), (y, v1)) };
                let q = [(r0 + x, vec2(u0, v0), NONE), (r1 + x, vec2(u1, v0), e), (r1 + y, vec2(u1, v1), NONE), (r0 + y, vec2(u0, v1), e)];
                let c = ec.of(e as usize).first().copied();
                let before = b.corner_verts.len();
                for (v, _, e) in q {
                    b.corner(at[v as usize], c.unwrap_or(NONE), e);
                }
                if b.end_face(c.map_or(NONE, |c| faces[c as usize])) {
                    let kept = &b.corner_verts[before..];
                    let mut k = 0;
                    for (v, t, _) in q {
                        if k < kept.len() && kept[k] == at[v as usize] {
                            uv.push(t);
                            k += 1;
                        }
                    }
                    while uv.len() < b.corner_verts.len() {
                        uv.push(vec2(u0, v0));
                    }
                }
            }
        }
        let walls = b.faces.len();
        if !closed {
            // a filled profile closes both ends
            for (row, end) in [(0, false), (rows - 1, true)] {
                b.turn_normals(Mat3::ZERO);
                for f in 0..m.face_count() {
                    let flip = of_part.get(&part[f]).is_some_and(|g| flipped[*g]) != end;
                    let r = m.face_range(f);
                    for i in 0..r.len() {
                        let c = if flip { r.end - 1 - i } else { r.start + i };
                        b.corner(at[(row * n + m.corner_verts[c]) as usize], c as u32, NONE);
                    }
                    b.end_face(f as u32);
                }
            }
        }
        let used: Vec<bool> = { let mut u = vec![false; b.pos.len()]; b.corner_verts.iter().for_each(|v| u[*v as usize] = true); u };
        if !used.iter().all(|u| *u) {
            // the inside of a filled profile leaves nothing on the way round
            let mut new = vec![NONE; used.len()];
            let keep: Vec<usize> = (0..used.len()).filter(|v| used[*v]).collect();
            keep.iter().enumerate().for_each(|(i, v)| new[*v] = i as u32);
            b.pos = keep.iter().map(|v| b.pos[*v]).collect();
            b.verts = Sources::from_ids(keep.iter().map(|v| b.verts.row(*v).next().map_or(NONE, |r| r.0)).collect());
            b.corner_verts.iter_mut().for_each(|v| *v = new[*v as usize]);
        }
        b.finish_with(|out| {
            out.face_smooth = (0..out.face_count()).map(|f| (f < walls) as u8).collect();
            if out.uv_maps.is_empty() && uv.len() <= out.corner_count() {
                uv.resize(out.corner_count(), Vec2::ZERO);
                out.uv_maps.push(UvMap { name: "UVMap".into(), data: uv.into() });
            }
        })
    }
}

/// A number per face that is equal for faces connected by edges.
pub(crate) fn face_parts(m: &Mesh) -> Vec<u32> {
    let (ec, faces) = (edge_corners(m), corner_faces(m));
    let mut sets = Sets::new(m.face_count());
    for e in 0..m.edge_count() {
        for w in ec.of(e).windows(2) {
            sets.join(faces[w[0] as usize], faces[w[1] as usize]);
        }
    }
    (0..m.face_count() as u32).map(|f| sets.find(f)).collect()
}

// ---------------------------------------------------------------- build, mask, edge split, weld, triangulate

/// Only some of the faces, with the vertices they need.
pub(crate) fn subset(m: &Mesh, faces: &[u32], keep_vert: impl Fn(usize) -> bool, keep_edge: impl Fn(usize) -> bool) -> Mesh {
    let mut used: Vec<bool> = (0..m.vert_count()).map(keep_vert).collect();
    for &f in faces {
        m.face_verts(f as usize).iter().for_each(|v| used[*v as usize] = true);
    }
    let mut b = Build::with_capacity(m, m.vert_count(), faces.len(), faces.len() * 4);
    let new: Vec<u32> = (0..m.vert_count()).map(|v| if used[v] { b.vert(m.positions[v], v as u32) } else { NONE }).collect();
    let mut edge_used: Vec<bool> = (0..m.edge_count()).map(|e| keep_edge(e) && m.edges[e].iter().all(|v| used[*v as usize])).collect();
    for &f in faces {
        m.corner_edges[m.face_range(f as usize)].iter().for_each(|e| edge_used[*e as usize] = true);
    }
    b.edges = (0..m.edge_count()).filter(|e| edge_used[*e]).map(|e| (m.edges[e].map(|v| new[v as usize]), e as u32)).collect();
    for &f in faces {
        let r = m.face_range(f as usize);
        for c in r {
            b.corner(new[m.corner_verts[c] as usize], c as u32, m.corner_edges[c]);
        }
        b.end_face(f);
    }
    b.finish()
}

pub(super) fn build(m: &Mesh, start: f32, duration: f32, reverse: bool, random: bool, seed: u32, frame: f32) -> Mesh {
    let mut t = if duration > 0.0 { ((frame - start) / duration).clamp(0.0, 1.0) } else if frame >= start { 1.0 } else { 0.0 };
    if reverse {
        t = 1.0 - t;
    }
    if t >= 1.0 {
        return m.clone();
    }
    // faces if there are any, else edges, else points
    let order = |n: usize| -> Vec<u32> {
        let mut o: Vec<u32> = (0..n as u32).collect();
        if random {
            let mut r = Rng::new(seed as u64);
            for i in (1..n).rev() {
                o.swap(i, r.index(i + 1));
            }
        }
        o.truncate((t * n as f32 + 1e-4) as usize);
        o
    };
    if m.face_count() > 0 {
        let mut f = order(m.face_count());
        f.sort_unstable();
        return subset(m, &f, |_| false, |_| false);
    }
    let mut keep = vec![false; m.edge_count().max(m.vert_count())];
    let edges = m.edge_count() > 0;
    order(if edges { m.edge_count() } else { m.vert_count() }).iter().for_each(|i| keep[*i as usize] = true);
    if !edges {
        return subset(m, &[], |v| keep[v], |_| false);
    }
    let mut used = vec![false; m.vert_count()];
    (0..m.edge_count()).filter(|e| keep[*e]).for_each(|e| m.edges[e].iter().for_each(|v| used[*v as usize] = true));
    subset(m, &[], |v| used[v], |e| keep[e])
}

pub(super) fn mask(m: &Mesh, group: &str, invert: bool, threshold: f32) -> Mesh {
    let Some(w) = group_weights(m, group) else { return m.clone() };
    let keep: Vec<bool> = w.iter().map(|w| (*w > threshold) != invert).collect();
    let faces: Vec<u32> = (0..m.face_count()).filter(|f| m.face_verts(*f).iter().all(|v| keep[*v as usize])).map(|f| f as u32).collect();
    subset(m, &faces, |v| keep[v], |_| true)
}

pub(super) fn edge_split(m: &Mesh, angle: f32, use_sharp: bool) -> Mesh {
    let fnrm = m.face_normals();
    let faces = corner_faces(m);
    let ec = edge_corners(m);
    let cos = angle.cos();
    let split = |e: usize| {
        let c = ec.of(e);
        c.len() != 2 || (use_sharp && m.edge_sharp.get(e).is_some_and(|s| *s != 0)) || fnrm[faces[c[0] as usize] as usize].dot(fnrm[faces[c[1] as usize] as usize]) < cos - 1e-6
    };
    // corners stay together where a kept edge joins their faces
    let mut sets = Sets::new(m.corner_count());
    for e in 0..m.edge_count() {
        if split(e) {
            continue;
        }
        let [a, b] = [ec.of(e)[0], ec.of(e)[1]];
        let (an, bn) = (next_corner(m, faces[a as usize], a), next_corner(m, faces[b as usize], b));
        if m.corner_verts[a as usize] == m.corner_verts[b as usize] {
            sets.join(a, b);
            sets.join(an, bn);
        } else {
            sets.join(a, bn);
            sets.join(an, b);
        }
    }
    let mut b = Build::with_capacity(m, m.vert_count(), m.face_count(), m.corner_count());
    for v in 0..m.vert_count() {
        b.vert(m.positions[v], v as u32);
    }
    let mut owner = vec![NONE; m.vert_count()];
    let mut at: HashMap<u32, u32> = HashMap::new();
    for f in 0..m.face_count() {
        for c in m.face_range(f) {
            let (v, s) = (m.corner_verts[c], sets.find(c as u32));
            if owner[v as usize] == NONE {
                owner[v as usize] = s;
            }
            let x = if owner[v as usize] == s { v } else { *at.entry(s).or_insert_with(|| b.vert(m.positions[v as usize], v)) };
            b.corner(x, c as u32, m.corner_edges[c]);
        }
        b.end_face(f as u32);
    }
    b.edges = (0..m.edge_count()).filter(|e| ec.of(*e).is_empty()).map(|e| (m.edges[e], e as u32)).collect();
    b.finish()
}

/// Merge vertices closer than `limit`; each group ends up at its average.
pub fn weld(m: &Mesh, limit: f32) -> Mesh {
    if limit < 0.0 || m.vert_count() < 2 {
        return m.clone();
    }
    let tree = PointGrid::new(&m.positions);
    let n = m.vert_count();
    let mut to: Vec<u32> = (0..n as u32).collect();
    let mut taken = vec![false; n];
    let mut merged = false;
    let mut b = Build::new(m);
    let mut pos = m.positions.to_vec();
    for v in 0..n {
        if taken[v] {
            continue;
        }
        let (mut sum, mut count) = (Vec3::ZERO, 0);
        tree.within(m.positions[v], limit, &mut |u| {
            if u as usize >= v && !taken[u as usize] {
                taken[u as usize] = true;
                to[u as usize] = v as u32;
                sum += m.positions[u as usize];
                count += 1;
            }
        });
        if count > 1 {
            merged = true;
            pos[v] = sum / count as f32;
        }
    }
    if !merged {
        return m.clone();
    }
    b.copy_all(Mat3::IDENTITY, false, |p| p);
    b.pos = pos;
    b.merge(&to);
    b.finish()
}

pub fn triangulate(m: &Mesh) -> Mesh {
    if (0..m.face_count()).all(|f| m.face_range(f).len() == 3) {
        return m.clone();
    }
    let (tris, face) = fill::triangles(m);
    let mut b = Build::with_capacity(m, m.vert_count(), tris.len(), tris.len() * 3);
    for v in 0..m.vert_count() {
        b.vert(m.positions[v], v as u32);
    }
    b.edges = m.edges.iter().enumerate().map(|(i, e)| (*e, i as u32)).collect();
    for (t, f) in tris.iter().zip(&face) {
        for i in 0..3 {
            let (c, n) = (t[i], t[(i + 1) % 3]);
            // diagonals have no flags to inherit
            b.corner(m.corner_verts[c as usize], c, if next_corner(m, *f, c) == n { m.corner_edges[c as usize] } else { NONE });
        }
        b.end_face(*f);
    }
    b.finish()
}
