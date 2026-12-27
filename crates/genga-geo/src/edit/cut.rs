//! Cutting along a plane, and tearing along edges.

use super::*;

pub(super) type Poly = Vec<(u32, Src)>;

/// Split the polygon that has both vertices along the line between them.
pub(super) fn split(polys: &mut Vec<Poly>, a: u32, b: u32) -> bool {
    split_path(polys, a, b, &[])
}
/// The same along a path of new points from `a` to `b`; every point brings its corner data.
pub(super) fn split_path(polys: &mut Vec<Poly>, a: u32, b: u32, path: &[(u32, Src)]) -> bool {
    for k in 0..polys.len() {
        let p = &polys[k];
        let (Some(i), Some(j)) = (p.iter().position(|c| c.0 == a), p.iter().position(|c| c.0 == b)) else { continue };
        let n = p.len();
        if i == j || path.is_empty() && ((i + 1) % n == j || (j + 1) % n == i) {
            return false;
        }
        let walk = |from: usize, to: usize| { let mut v = vec![p[from]]; let mut x = from; while x != to { x = (x + 1) % n; v.push(p[x]); } v };
        let (mut one, mut two) = (walk(i, j), walk(j, i));
        one.extend(path.iter().rev());
        two.extend(path);
        polys[k] = one;
        polys.push(two);
        return true;
    }
    false
}
pub(super) fn inside_polygon(p: Vec2, poly: &[Vec2]) -> bool {
    let mut c = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
    }
    c
}

/// Which side of the cut goes away.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Clear {
    #[default]
    Nothing,
    /// the side the plane normal points to
    Above,
    Below,
}
/// Cut the faces (all of them: every face flagged) along a plane. `fill` closes the cut; without
/// clearing a side it makes two closed halves.
pub fn bisect(m: &Mesh, faces: &[bool], point: Vec3, normal: Vec3, clear: Clear, fill: bool) -> Result<Edited> {
    let normal = normal.try_normalize().ok_or_else(|| Error::invalid("the plane normal has no length; pass for example \"x\" or [1, 0, 0]"))?;
    if fill && clear == Clear::Nothing {
        let (a, b) = (bisect(m, faces, point, normal, Clear::Below, true)?, bisect(m, faces, point, normal, Clear::Above, true)?);
        let (nv, nf) = (a.mesh.vert_count() as u32, a.mesh.face_count() as u32);
        let mut out = Edited::new(concat(&a.mesh, &b.mesh));
        out.faces = a.faces.into_iter().chain(b.faces.into_iter().map(|f| f + nf)).collect();
        out.verts = a.verts.into_iter().chain(b.verts.into_iter().map(|v| v + nv)).collect();
        return Ok(out);
    }
    let t = Topo::new(m);
    let eps = (m.bounds().size().max_element() * 1e-6).clamp(1e-9, 1e-4);
    let dist: Vec<f32> = m.positions.iter().map(|p| (*p - point).dot(normal)).collect();
    let side = |v: u32| { let d = dist[v as usize]; if d > eps { 1i8 } else if d < -eps { -1 } else { 0 } };
    let mut b = Build::new(m);
    let nv = m.vert_count() as u32;
    // one new vertex on every edge that crosses, where a flagged face (or no face) has it
    let mut cuts = Cuts::new(m, 1);
    for e in 0..m.edge_count() as u32 {
        let [x, y] = m.edges[e as usize];
        if side(x) * side(y) < 0 && (t.edge_valence(e) == 0 || t.edge_faces(e).any(|f| faces[f as usize])) {
            let u = (dist[x as usize] / (dist[x as usize] - dist[y as usize])).clamp(0.0, 1.0);
            cuts.add(&mut b, e, std::iter::once(u), |_, p| p);
        }
    }
    let gone = match clear {
        Clear::Nothing => 0,
        Clear::Above => 1,
        Clear::Below => -1,
    };
    let at = |v: u32| if v < nv { side(v) } else { 0 };
    let mut new_lines: Vec<[u32; 2]> = vec![];
    for f in 0..m.face_count() as u32 {
        let v = m.face_verts(f as usize);
        let (lo, hi) = v.iter().fold((0, 0), |a, v| (a.0.min(side(*v)), a.1.max(side(*v))));
        let cut = m.corner_edges[m.face_range(f as usize)].iter().any(|e| cuts.first[*e as usize] != NONE);
        if !faces[f as usize] {
            if cut {
                let r = cuts.ring(&mut b, &t, f);
                b.kill_face(f);
                b.face(f, r);
            }
            continue;
        }
        if lo == 0 || hi == 0 {
            if gone != 0 && lo + hi == gone {
                b.kill_face(f);
            } else if cut {
                let r = cuts.ring(&mut b, &t, f);
                b.kill_face(f);
                b.face(f, r);
            }
            continue;
        }
        let ring = cuts.ring(&mut b, &t, f);
        // points on the line, in order along it
        let n = m.face_normal_raw(f as usize).normalize_or(Vec3::Z);
        let line = n.cross(normal).normalize_or_zero();
        let mut on: Vec<u32> = ring.iter().map(|c| c.0).filter(|v| at(*v) == 0).collect();
        on.sort_by(|x, y| b.position(*x).dot(line).total_cmp(&b.position(*y).dot(line)));
        let mut polys = vec![ring];
        if on.len() == 2 {
            if split(&mut polys, on[0], on[1]) {
                new_lines.push([on[0], on[1]]);
            }
        } else {
            let u = n.any_orthonormal_vector();
            let w = n.cross(u);
            let flat = |p: Vec3| vec2(p.dot(u), p.dot(w));
            let outline: Vec<Vec2> = polys[0].iter().map(|c| flat(b.position(c.0))).collect();
            for p in on.windows(2) {
                if inside_polygon(flat((b.position(p[0]) + b.position(p[1])) * 0.5), &outline) && split(&mut polys, p[0], p[1]) {
                    new_lines.push([p[0], p[1]]);
                }
            }
        }
        // bent faces can still have both sides in one piece: cut off runs of one side
        let mut i = 0;
        while i < polys.len() {
            let p = &polys[i];
            let (lo, hi) = p.iter().fold((0, 0), |a, c| (a.0.min(at(c.0)), a.1.max(at(c.0))));
            if lo < 0 && hi > 0 {
                let k = p.len();
                let zeros: Vec<usize> = (0..k).filter(|j| at(p[*j].0) == 0).collect();
                let run = zeros.iter().enumerate().find_map(|(q, z)| { let next = zeros[(q + 1) % zeros.len()]; let len = (next + k - z) % k; (len > 1 && len < k - 1).then_some((p[*z].0, p[next].0)) });
                if let Some((x, y)) = run {
                    if split(&mut polys, x, y) {
                        new_lines.push([x, y]);
                        continue;
                    }
                }
            }
            i += 1;
        }
        b.kill_face(f);
        for p in polys {
            // very bent faces can keep a piece with points on both sides
            if gone == 0 {
                b.face(f, p);
            } else if p.iter().any(|c| at(c.0) != 0 && at(c.0) != gone) || p.iter().all(|c| at(c.0) == 0) {
                b.face(f, p.into_iter().filter(|c| at(c.0) != gone));
            }
        }
    }
    for e in 0..m.edge_count() as u32 {
        let [x, y] = m.edges[e as usize];
        let c = cuts.first[e as usize];
        if t.edge_valence(e) == 0 {
            if c != NONE {
                b.kill_edge(e);
                for v in [x, y] {
                    if gone == 0 || side(v) != gone {
                        b.edge(v, c, e);
                    }
                }
            } else if gone != 0 && (side(x) == gone || side(y) == gone) {
                b.kill_edge(e);
            }
        }
    }
    if gone != 0 {
        // loose points, and corners of faces that go
        for v in 0..nv {
            let own = &t.vert_corners()[v as usize];
            if side(v) == gone && own.iter().all(|c| faces[t.face_of(*c) as usize]) {
                b.kill_vert(v);
            }
        }
    }
    let total = b.vert_total();
    let r = b.finish();
    let mut out = Edited::new(r.mesh);
    let on: Vec<bool> = { let mut o = vec![false; out.mesh.vert_count()]; (0..total).filter(|v| at(*v) == 0 && r.verts[*v as usize] != NONE).for_each(|v| o[r.verts[v as usize] as usize] = true); o };
    let edges: Vec<u32> = (0..out.mesh.edge_count() as u32).filter(|e| out.mesh.edges[*e as usize].iter().all(|v| on[*v as usize])).collect();
    if fill && gone != 0 {
        let e = fill_flat(&out.mesh, &edges, normal * gone as f32);
        if !e.faces.is_empty() {
            return Ok(e);
        }
        out.note = Some("nothing to fill: the cut is not closed".into());
    }
    out.edges = edges;
    out.verts = (0..on.len() as u32).filter(|v| on[*v as usize]).collect();
    Ok(out)
}

/// Tear the mesh open along edges: faces on both sides get their own vertices.
pub fn split_edges(m: &Mesh, edges: &[u32]) -> Edited {
    tear(m, edges, |_| true).0
}
/// The same, only at vertices that `may` come apart, and which vertex every corner of the old mesh has
/// in the new one.
pub(super) fn tear(m: &Mesh, edges: &[u32], may: impl Fn(u32) -> bool) -> (Edited, Vec<u32>) {
    let t = Topo::new(m);
    let cut = mask(m.edge_count(), edges);
    let mut b = Build::new(m);
    // corners around a vertex stay together when joined through edges that are not cut
    let mut vert = m.corner_verts.to_vec();
    let mut touched = vec![false; m.vert_count()];
    edges.iter().flat_map(|e| m.edges[*e as usize]).for_each(|v| touched[v as usize] = may(v));
    let mut changed = vec![false; m.face_count()];
    for v in (0..m.vert_count()).filter(|v| touched[*v]) {
        let around = &t.vert_corners()[v];
        let mut group = vec![NONE; around.len()];
        let mut n = 0;
        for i in 0..around.len() {
            if group[i] != NONE {
                continue;
            }
            group[i] = n;
            let mut todo = vec![i];
            while let Some(j) = todo.pop() {
                for e in [m.corner_edges[around[j] as usize], m.corner_edges[t.prev(around[j]) as usize]] {
                    if cut[e as usize] {
                        continue;
                    }
                    for (q, c) in around.iter().enumerate() {
                        if group[q] == NONE && (m.corner_edges[*c as usize] == e || m.corner_edges[t.prev(*c) as usize] == e) {
                            group[q] = n;
                            todo.push(q);
                        }
                    }
                }
            }
            n += 1;
        }
        let copies: Vec<u32> = (1..n).map(|_| b.copy_vert(v as u32)).collect();
        for (q, c) in around.iter().enumerate() {
            if group[q] > 0 {
                vert[*c as usize] = copies[group[q] as usize - 1];
                changed[t.face_of(*c) as usize] = true;
            }
        }
    }
    let mut torn = vec![];
    for f in (0..m.face_count()).filter(|f| changed[*f]) {
        b.kill_face(f as u32);
        b.face(f as u32, m.face_range(f).map(|c| (vert[c], Src::copy(c as u32))));
        for c in m.face_range(f) {
            let n = t.next(c as u32) as usize;
            b.style(vert[c], vert[n], m.corner_edges[c]);
        }
    }
    for e in edges {
        for c in &t.edge_corners()[*e as usize] {
            torn.push((vert[*c as usize], vert[t.next(*c) as usize]));
        }
    }
    let r = b.finish();
    let mut out = Edited::new(r.mesh);
    let t = Topo::new(&out.mesh);
    let mut found: Vec<u32> = torn.into_iter().filter_map(|(x, y)| t.find_edge(r.verts[x as usize], r.verts[y as usize])).collect();
    found.sort_unstable();
    found.dedup();
    drop(t);
    out.edges = found;
    vert.iter_mut().for_each(|v| *v = r.verts[*v as usize]);
    (out, vert)
}
