//! Inset: new faces along the inner side of a border.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inset {
    pub thickness: f32,
    /// raise (or sink) the inner faces along their normals
    pub depth: f32,
    /// open borders of the mesh are inset as well
    pub boundary: bool,
    /// the same distance from every edge; otherwise corners move by `thickness`
    pub even: bool,
}
impl Default for Inset {
    fn default() -> Self {
        Inset { thickness: 0.1, depth: 0.0, boundary: true, even: true }
    }
}

/// Weights of a face's corners at a point in its plane (mean value coordinates).
pub fn face_weights(m: &Mesh, f: u32, p: Vec3) -> Vec<(u32, f32)> {
    let r = m.face_range(f as usize);
    let n = m.face_normal_raw(f as usize).normalize_or(Vec3::Z);
    let p = p - n * (p - m.face_center(f as usize)).dot(n);
    let k = r.len();
    let d: Vec<Vec3> = r.clone().map(|c| m.positions[m.corner_verts[c] as usize] - p).collect();
    let size = d.iter().map(|d| d.length()).fold(0.0, f32::max).max(1e-20);
    let mut w = vec![0f32; k];
    for i in 0..k {
        let j = (i + 1) % k;
        let (a, b) = (d[i], d[j]);
        let (la, lb) = (a.length(), b.length());
        if la < size * 1e-6 {
            return vec![((r.start + i) as u32, 1.0)];
        }
        let cross = a.cross(b).dot(n);
        let dot = a.dot(b);
        if cross.abs() < size * size * 1e-7 && dot <= 0.0 {
            // on this edge
            let t = la / (la + lb).max(1e-20);
            return vec![((r.start + i) as u32, 1.0 - t), ((r.start + j) as u32, t)];
        }
        // tan(half angle), signed
        let t = cross / (la * lb + dot).max(1e-20);
        w[i] += t / la;
        w[j] += t / lb.max(size * 1e-6);
    }
    let sum: f32 = w.iter().sum();
    if !sum.is_finite() || sum.abs() < 1e-20 {
        return r.map(|c| (c as u32, 1.0 / k as f32)).collect();
    }
    w.into_iter().zip(r).map(|(x, c)| (c as u32, x / sum)).collect()
}

/// Inward offset at a corner between two border edges with inward directions `t1`, `t2` (unit).
fn corner_offset(t1: Vec3, t2: Vec3, even: bool) -> Vec3 {
    let m = (t1 + t2).normalize_or(t1);
    if even { m / m.dot(t1).max(0.05) } else { m }
}

/// Inset selected faces as one region.
pub fn inset_region(m: &Mesh, faces: &[u32], o: &Inset) -> Edited {
    let t = Topo::new(m);
    let sel = mask(m.face_count(), faces);
    let ec = t.edge_corners();
    // edges that get a strip
    let strip: Vec<bool> = ec.iter().map(|c| c.iter().filter(|c| sel[t.face_of(**c) as usize]).count() == 1 && (o.boundary || c.len() > 1)).collect();
    let inner = |c: u32| sel[t.face_of(c) as usize];
    let normals = m.face_normals();
    let inward = |c: u32| {
        let (a, b) = (m.corner_verts[c as usize], m.corner_verts[t.next(c) as usize]);
        normals[t.face_of(c) as usize].cross((m.positions[b as usize] - m.positions[a as usize]).normalize_or_zero())
    };
    // around every vertex the selected corners form fans, separated by strips and unselected faces;
    // each fan that touches a strip gets its own new vertex
    let mut fan = vec![NONE; m.corner_count()];
    struct Fan {
        vert: u32,
        corners: Vec<u32>,
        offset: Vec3,
        lift: Vec3,
    }
    let mut fans: Vec<Fan> = vec![];
    for v in 0..m.vert_count() as u32 {
        let around = &t.vert_corners()[v as usize];
        if !around.iter().any(|c| inner(*c) && (strip[m.corner_edges[*c as usize] as usize] || strip[m.corner_edges[t.prev(*c) as usize] as usize])) {
            continue;
        }
        for c0 in around.iter().copied() {
            if !inner(c0) || fan[c0 as usize] != NONE {
                continue;
            }
            let id = fans.len() as u32;
            let mut corners = vec![c0];
            fan[c0 as usize] = id;
            let mut i = 0;
            while i < corners.len() {
                let c = corners[i];
                i += 1;
                // over both edges of this corner to the next selected face
                for e in [m.corner_edges[c as usize], m.corner_edges[t.prev(c) as usize]] {
                    if strip[e as usize] || ec[e as usize].len() != 2 {
                        continue;
                    }
                    for f in t.edge_faces(e).filter(|f| *f != t.face_of(c) && sel[*f as usize]) {
                        if let Some(d) = t.corner_at(f, v) {
                            if fan[d as usize] == NONE {
                                fan[d as usize] = id;
                                corners.push(d);
                            }
                        }
                    }
                }
            }
            // the two ends of the fan
            let mut ends: Vec<Vec3> = vec![];
            let mut free: Option<Vec3> = None;
            let p = m.positions[v as usize];
            for c in &corners {
                let q = t.prev(*c);
                for (e, side, far) in [(m.corner_edges[*c as usize], *c, m.corner_verts[t.next(*c) as usize]), (m.corner_edges[q as usize], q, m.corner_verts[q as usize])] {
                    if strip[e as usize] {
                        ends.push(inward(side));
                    } else if ec[e as usize].len() != 2 || t.edge_faces(e).any(|f| !sel[f as usize]) {
                        free = Some((m.positions[far as usize] - p).normalize_or_zero());
                    }
                }
            }
            let offset = match (ends.as_slice(), free) {
                ([], _) => Vec3::ZERO,
                ([a], Some(d)) => d * if o.even { 1.0 / d.dot(*a).max(0.05) } else { 1.0 },
                ([a], None) => *a,
                ([a, .., b], _) => {
                    // in a bend, stay on the surface: slide along the edge that crosses the bend
                    let bend = corners.iter().find_map(|c| {
                        let e = m.corner_edges[*c as usize];
                        let d = (m.positions[t.across(e, v) as usize] - p).normalize_or_zero();
                        (corners.len() == 2 && !strip[e as usize] && ec[e as usize].len() == 2 && t.edge_faces(e).all(|f| sel[f as usize]) && normals[t.face_of(corners[0]) as usize].dot(normals[t.face_of(corners[1]) as usize]) < 0.9999 && (d.dot(*a) - d.dot(*b)).abs() < 1e-3 && d.dot(*a) > 0.05).then_some(d / d.dot(*a))
                    });
                    bend.unwrap_or_else(|| corner_offset(*a, *b, o.even))
                }
            };
            fans.push(Fan { vert: v, corners, offset, lift: Vec3::ZERO });
        }
    }
    let thickness = o.thickness;
    // room: no new edge may turn around
    let mut most = f32::INFINITY;
    for f in faces {
        let r = m.face_range(*f as usize);
        for c in r {
            let (a, b) = (fan[c], fan[t.next(c as u32) as usize]);
            let e = m.positions[m.corner_verts[t.next(c as u32) as usize] as usize] - m.positions[m.corner_verts[c] as usize];
            let off = |f: u32| if f == NONE { Vec3::ZERO } else { fans[f as usize].offset };
            let shrink = (off(a) - off(b)).dot(e.normalize_or_zero());
            if shrink > 1e-6 {
                most = most.min(e.length() / shrink);
            }
        }
    }
    let (thickness, note) = clamp(thickness, most);
    if o.depth != 0.0 {
        let lift = even_normals(m, faces.iter().copied());
        fans.iter_mut().for_each(|f| f.lift = lift[f.vert as usize] * o.depth);
    }

    let mut b = Build::new(m);
    let ids: Vec<u32> = fans
        .iter()
        .map(|f| {
            let flat = m.positions[f.vert as usize] + f.offset * thickness;
            // data at the new place: from the face it lies in
            let at = f.corners.iter().copied().max_by(|a, b| { let s = |c: u32| -(flat - m.positions[f.vert as usize]).dot(normals[t.face_of(c) as usize]).abs(); s(*a).total_cmp(&s(*b)) }).unwrap();
            let w: Vec<(u32, f32)> = face_weights(m, t.face_of(at), flat).into_iter().map(|(c, w)| (m.corner_verts[c as usize], w)).collect();
            let s = b.mix(&w);
            b.vert(flat + f.lift, s)
        })
        .collect();
    let mut srcs = vec![Src::DEFAULT; m.corner_count()];
    if !m.uv_maps.is_empty() || !m.colors.is_empty() || !m.corner_normals.is_empty() || m.attributes.iter().any(|a| a.domain == Domain::Corner) {
        for (i, f) in fans.iter().enumerate() {
            let flat = b.position(ids[i]) - f.lift;
            for c in &f.corners {
                srcs[*c as usize] = b.mix(&face_weights(m, t.face_of(*c), flat));
            }
        }
    }
    if o.depth != 0.0 {
        // inside the region vertices only rise
        let lift = even_normals(m, faces.iter().copied());
        let mut touched = vec![false; m.vert_count()];
        (0..m.face_count()).filter(|f| !sel[*f]).for_each(|f| m.face_verts(f).iter().for_each(|v| touched[*v as usize] = true));
        fans.iter().for_each(|f| touched[f.vert as usize] = true);
        for f in faces {
            for v in m.face_verts(*f as usize) {
                if !std::mem::replace(&mut touched[*v as usize], true) {
                    b.set_position(*v, m.positions[*v as usize] + lift[*v as usize] * o.depth);
                }
            }
        }
    }
    let mut out = vec![];
    for f in faces {
        let r = m.face_range(*f as usize);
        if r.clone().all(|c| fan[c] == NONE) {
            out.push(*f);
            continue;
        }
        b.kill_face(*f);
        out.push(b.face(*f, r.clone().map(|c| if fan[c] == NONE { (m.corner_verts[c], Src::copy(c as u32)) } else { (ids[fan[c] as usize], srcs[c]) })));
        for c in r.map(|c| c as u32) {
            let n = t.next(c);
            let e = m.corner_edges[c as usize];
            let new = |c: u32| if fan[c as usize] == NONE { m.corner_verts[c as usize] } else { ids[fan[c as usize] as usize] };
            b.style(new(c), new(n), e);
            if strip[e as usize] {
                b.fresh = o.depth != 0.0;
                b.face(*f, [(m.corner_verts[c as usize], Src::copy(c)), (m.corner_verts[n as usize], Src::copy(n)), (new(n), srcs[n as usize]), (new(c), srcs[c as usize])]);
                b.fresh = false;
            }
        }
    }
    Edited { note, ..Edited::faces(b.finish(), out) }
}
fn clamp(thickness: f32, most: f32) -> (f32, Option<String>) {
    let limit = most * 0.99;
    if thickness.abs() > limit && thickness > 0.0 {
        (limit, Some(format!("thickness {thickness} does not fit into the faces; used {:.4}", limit)))
    } else {
        (thickness, None)
    }
}

/// Inset every face by itself.
pub fn inset_faces(m: &Mesh, faces: &[u32], o: &Inset) -> Edited {
    let mut b = Build::new(m);
    let mut out = vec![];
    let mut note = None;
    for f in faces {
        let r = m.face_range(*f as usize);
        let k = r.len();
        let n = m.face_normal_raw(*f as usize).normalize_or(Vec3::Z);
        let p: Vec<Vec3> = r.clone().map(|c| m.positions[m.corner_verts[c] as usize]).collect();
        let dir: Vec<Vec3> = (0..k).map(|i| (p[(i + 1) % k] - p[i]).normalize_or_zero()).collect();
        let offset: Vec<Vec3> = (0..k).map(|i| corner_offset(n.cross(dir[(i + k - 1) % k]), n.cross(dir[i]), o.even)).collect();
        let mut most = f32::INFINITY;
        for i in 0..k {
            let j = (i + 1) % k;
            let shrink = (offset[i] - offset[j]).dot(dir[i]);
            if shrink > 1e-6 {
                most = most.min(p[i].distance(p[j]) / shrink);
            }
        }
        let (thickness, x) = clamp(o.thickness, most);
        note = note.or(x);
        b.kill_face(*f);
        let (mut ids, mut srcs) = (Vec::with_capacity(k), Vec::with_capacity(k));
        for i in 0..k {
            let flat = p[i] + offset[i] * thickness;
            let w = face_weights(m, *f, flat);
            srcs.push(b.mix(&w));
            let s = b.mix(&w.iter().map(|(c, w)| (m.corner_verts[*c as usize], *w)).collect::<Vec<_>>());
            ids.push(b.vert(flat + n * o.depth, s));
        }
        out.push(b.face(*f, ids.iter().copied().zip(srcs.iter().copied())));
        b.fresh = o.depth != 0.0;
        for i in 0..k {
            let j = (i + 1) % k;
            let (c, d) = ((r.start + i) as u32, (r.start + j) as u32);
            b.style(ids[i], ids[j], m.corner_edges[c as usize]);
            b.face(*f, [(m.corner_verts[c as usize], Src::copy(c)), (m.corner_verts[d as usize], Src::copy(d)), (ids[j], srcs[j]), (ids[i], srcs[i])]);
        }
        b.fresh = false;
    }
    Edited { note, ..Edited::faces(b.finish(), out) }
}

/// A new vertex in the middle of each face, joined to its corners.
pub fn poke(m: &Mesh, faces: &[u32], offset: f32) -> Edited {
    let mut b = Build::new(m);
    let mut out = vec![];
    for f in faces {
        let r = m.face_range(*f as usize);
        // area weighted middle, so uneven corners do not pull it aside
        let c = m.face_center(*f as usize);
        let v = m.face_verts(*f as usize);
        let (mut sum, mut area) = (Vec3::ZERO, 0.0);
        for i in 0..v.len() {
            let (p, q) = (m.positions[v[i] as usize], m.positions[v[(i + 1) % v.len()] as usize]);
            let a = (p - c).cross(q - c).length();
            (sum, area) = (sum + (p + q + c) / 3.0 * a, area + a);
        }
        let c = if area > 0.0 { sum / area } else { c };
        let w = face_weights(m, *f, c);
        let s = b.mix(&w);
        let vs = b.mix(&w.iter().map(|(c, w)| (m.corner_verts[*c as usize], *w)).collect::<Vec<_>>());
        let mid = b.vert(c + m.face_normal_raw(*f as usize).normalize_or_zero() * offset, vs);
        b.kill_face(*f);
        b.fresh = offset != 0.0;
        for i in 0..r.len() {
            let (x, y) = ((r.start + i) as u32, (r.start + (i + 1) % r.len()) as u32);
            out.push(b.face(*f, [(m.corner_verts[x as usize], Src::copy(x)), (m.corner_verts[y as usize], Src::copy(y)), (mid, s)]));
        }
    }
    Edited::faces(b.finish(), out)
}
