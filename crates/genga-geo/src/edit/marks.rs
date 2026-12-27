//! What a mesh carries besides its shape: face directions, shading, edge marks, materials, colours,
//! vertex groups, shape keys. Nothing here changes the number of elements.

use super::*;

/// Turn faces around. Every corner keeps its data.
pub fn flip(m: &Mesh, faces: &[u32]) -> Mesh {
    let turn = mask(m.face_count(), faces);
    // old corner for every new one: the first stays, the rest runs backwards
    let mut from: Vec<u32> = (0..m.corner_count() as u32).collect();
    for f in (0..m.face_count()).filter(|f| turn[*f]) {
        from[m.face_range(f)][1..].reverse();
    }
    fn pick<T: Copy>(b: &mut Buf<T>, from: &[u32]) {
        if b.len() == from.len() && !b.is_empty() {
            *b = from.iter().map(|c| b[*c as usize]).collect();
        }
    }
    let mut out = m.clone();
    out.primitive = None;
    pick(&mut out.corner_verts, &from);
    out.uv_maps.iter_mut().for_each(|u| pick(&mut u.data, &from));
    out.colors.iter_mut().filter(|c| c.domain == Domain::Corner).for_each(|c| pick(&mut c.data, &from));
    for a in out.attributes.iter_mut().filter(|a| a.domain == Domain::Corner) {
        match &mut a.data {
            AttributeData::Float(d) => pick(d, &from),
            AttributeData::Int(d) => pick(d, &from),
            AttributeData::Vector(d) => pick(d, &from),
            AttributeData::Color(d) => pick(d, &from),
        }
    }
    pick(&mut out.corner_normals, &from);
    let edges = out.corner_edges.make_mut();
    for f in (0..m.face_count()).filter(|f| turn[*f]) {
        edges[m.face_range(f)].reverse();
        if !m.corner_normals.is_empty() {
            out.corner_normals.make_mut()[m.face_range(f)].iter_mut().for_each(|n| *n = -*n);
        }
    }
    out
}
/// Connected faces and whether each is wound against the first one of its part. Parts are joined over
/// edges with exactly two faces. Returns (part per face, against, parts, all edges closed per part).
fn windings(t: &Topo, within: Option<&[bool]>) -> (Vec<u32>, Vec<bool>, usize, Vec<bool>) {
    let m = t.m;
    let nf = m.face_count();
    let used = |f: u32| within.is_none_or(|w| w[f as usize]);
    let (mut part, mut against) = (vec![NONE; nf], vec![false; nf]);
    let mut closed = vec![];
    let mut todo = vec![];
    for first in 0..nf as u32 {
        if part[first as usize] != NONE || !used(first) {
            continue;
        }
        let p = closed.len() as u32;
        closed.push(true);
        part[first as usize] = p;
        todo.push(first);
        while let Some(f) = todo.pop() {
            for c in m.face_range(f as usize) {
                let [a, b] = t.edge_corners()[m.corner_edges[c] as usize] else {
                    closed[p as usize] = false;
                    continue;
                };
                let o = if a as usize == c { b } else { a };
                let g = t.face_of(o);
                if !used(g) {
                    closed[p as usize] = false;
                } else if part[g as usize] == NONE {
                    part[g as usize] = p;
                    against[g as usize] = against[f as usize] != (m.corner_verts[o as usize] == m.corner_verts[c]);
                    todo.push(g);
                }
            }
        }
    }
    let n = closed.len();
    (part, against, n, closed)
}
/// Make neighbours agree and turn every part outwards (or inwards). Flat open sheets keep the
/// direction most of their area has. Only the faces in `within` are looked at. Returns the number of
/// faces turned.
pub fn point_outside(m: &Mesh, within: Option<&[bool]>, inside: bool) -> (Mesh, usize) {
    let t = Topo::new(m);
    let (part, against, n, _) = windings(&t, within);
    // area and middle per part, then how much of it looks away from the middle
    let mut sums = vec![(0f64, glam::DVec3::ZERO, 0f64, 0f64, 0f64); n];
    let normal: Vec<Vec3> = (0..m.face_count()).into_par_iter().with_min_len(1024).map(|f| m.face_normal_raw(f)).collect();
    let center: Vec<Vec3> = (0..m.face_count()).into_par_iter().with_min_len(1024).map(|f| m.face_center(f)).collect();
    for f in (0..m.face_count()).filter(|f| part[*f] != NONE) {
        let s = &mut sums[part[f] as usize];
        let a = normal[f].length() as f64;
        s.0 += a;
        s.1 += center[f].as_dvec3() * a;
        s.4 += if against[f] { -a } else { a };
    }
    for f in (0..m.face_count()).filter(|f| part[*f] != NONE) {
        let s = &mut sums[part[f] as usize];
        let d = center[f].as_dvec3() - s.1 / s.0.max(1e-300);
        let a = normal[f].length() as f64;
        s.2 += d.dot(normal[f].as_dvec3()) * if against[f] { -1.0 } else { 1.0 };
        s.3 += d.length() * a;
    }
    let turn: Vec<bool> = sums.iter().map(|s| if s.2.abs() > 1e-3 * s.3 { (s.2 < 0.0) != inside } else { s.4 < 0.0 }).collect();
    let faces: Vec<u32> = (0..m.face_count() as u32).filter(|f| { let p = part[*f as usize]; p != NONE && against[*f as usize] != turn[p as usize] }).collect();
    let n = faces.len();
    (if n == 0 { m.clone() } else { flip(m, &faces) }, n)
}
/// Faces of closed parts whose walls all look inwards.
pub fn inside_out(m: &Mesh) -> Vec<u32> {
    let t = Topo::new(m);
    let (part, against, n, closed) = windings(&t, None);
    let mut volume = vec![0f64; n];
    let mut mixed = vec![false; n];
    let o = m.bounds().center();
    for f in 0..m.face_count() {
        volume[part[f] as usize] += (m.face_center(f) - o).dot(m.face_normal_raw(f)) as f64;
        mixed[part[f] as usize] |= against[f];
    }
    (0..m.face_count() as u32).filter(|f| { let p = part[*f as usize] as usize; closed[p] && !mixed[p] && volume[p] < 0.0 }).collect()
}

/// Smooth or flat shading of faces. With `angle` (radians) edges bent more than that stay crisp.
pub fn shade(m: &Mesh, faces: &[bool], smooth: bool, angle: Option<f32>) -> Mesh {
    let mut out = m.clone();
    out.corner_normals = Buf::new();
    if !smooth && !m.face_smooth.contains(&1) {
        return out;
    }
    let mut s = m.face_smooth.to_vec();
    s.resize(m.face_count(), 0);
    s.iter_mut().zip(faces).filter(|(_, f)| **f).for_each(|(s, _)| *s = smooth as u8);
    out.face_smooth = if s.contains(&1) { s.into() } else { Buf::new() };
    if let Some(angle) = angle.filter(|_| smooth) {
        let t = Topo::new(m);
        let bend = crate::select::bend_angles(&t);
        let mut sharp = m.edge_sharp.to_vec();
        sharp.resize(m.edge_count(), 0);
        for (e, s) in sharp.iter_mut().enumerate() {
            if t.edge_faces(e as u32).any(|f| faces[f as usize]) {
                *s = (bend[e] > angle) as u8;
            }
        }
        out.edge_sharp = if sharp.contains(&1) { sharp.into() } else { Buf::new() };
    }
    out
}
/// Custom normals that follow the big faces: bevels and small details shade like the flat surfaces
/// beside them ("weighted normals").
pub fn weighted_normals(m: &Mesh) -> Mesh {
    let t = Topo::new(m);
    let raw: Vec<Vec3> = (0..m.face_count()).map(|f| m.face_normal_raw(f)).collect();
    let mut out = vec![Vec3::ZERO; m.corner_count()];
    for around in t.vert_corners().iter() {
        // corners joined over edges that are smooth on both sides
        let mut group: Vec<usize> = (0..around.len()).collect();
        let smooth = |c: u32, e: u32| m.is_smooth(t.face_of(c) as usize) && !m.edge_sharp.get(e as usize).is_some_and(|s| *s != 0) && t.edge_valence(e) == 2;
        for i in 0..around.len() {
            for j in 0..i {
                let sides = |c: u32| [m.corner_edges[c as usize], m.corner_edges[t.prev(c) as usize]];
                let shared = sides(around[i]).into_iter().find(|e| sides(around[j]).contains(e));
                if shared.is_some_and(|e| smooth(around[i], e) && smooth(around[j], e)) {
                    let (a, b) = (group[i], group[j]);
                    group.iter_mut().filter(|g| **g == a).for_each(|g| *g = b);
                }
            }
        }
        for i in 0..around.len() {
            // the biggest faces decide, equal ones share
            let mine = || (0..around.len()).filter(|j| group[*j] == group[i]).map(|j| raw[t.face_of(around[j]) as usize]);
            let big = mine().map(|n| n.length()).fold(0.0, f32::max);
            out[around[i] as usize] = mine().filter(|n| n.length() > big * 0.25).sum::<Vec3>().normalize_or(raw[t.face_of(around[i]) as usize].normalize_or(Vec3::Z));
        }
    }
    let mut r = m.clone();
    r.corner_normals = out.into();
    r
}

/// Marks an edge can carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Sharp,
    Seam,
    Crease,
    Bevel,
}
/// Set a mark on edges; sharp and seam are on from 0.5, crease and bevel weight go from 0 to 1.
pub fn mark(m: &mut Mesh, edges: &[u32], what: Mark, value: f32) {
    let n = m.edge_count();
    let v = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
    fn set<T: Copy + PartialEq>(b: &mut Buf<T>, n: usize, edges: &[u32], zero: T, v: T) {
        let mut d = std::mem::take(b).into_vec();
        d.resize(n, zero);
        edges.iter().for_each(|e| d[*e as usize] = v);
        *b = if d.iter().all(|x| *x == zero) { Buf::new() } else { d.into() };
    }
    match what {
        Mark::Sharp => set(&mut m.edge_sharp, n, edges, 0, (v >= 0.5) as u8),
        Mark::Seam => set(&mut m.edge_seam, n, edges, 0, (v >= 0.5) as u8),
        Mark::Crease => set(&mut m.edge_crease, n, edges, 0.0, v),
        Mark::Bevel => set(&mut m.edge_bevel_weight, n, edges, 0.0, v),
    }
}
/// Put faces into a material slot.
pub fn set_material(m: &mut Mesh, faces: &[u32], slot: u32) {
    let mut d = std::mem::take(&mut m.face_material).into_vec();
    d.resize(m.face_count(), 0);
    faces.iter().for_each(|f| d[*f as usize] = slot);
    m.face_material = if d.iter().all(|x| *x == 0) { Buf::new() } else { d.into() };
}
/// Colour vertices (point attributes) or corners. Creates the attribute, white elsewhere, and makes it
/// the active one.
pub fn paint(m: &mut Mesh, name: &str, domain: Domain, items: &[u32], color: [f32; 4]) {
    let i = m.colors.iter().position(|c| c.name == name).unwrap_or_else(|| {
        m.colors.push(ColorAttribute { name: name.into(), domain, data: Buf::new() });
        m.colors.len() - 1
    });
    m.active_color = i;
    let n = if m.colors[i].domain == Domain::Corner { m.corner_count() } else { m.vert_count() };
    let mut d = std::mem::take(&mut m.colors[i].data).into_vec();
    d.resize(n, [1.0; 4]);
    items.iter().for_each(|c| d[*c as usize] = color);
    m.colors[i].data = d.into();
}

/// How [`set_weights`] combines with what is there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeightMode {
    #[default]
    Replace,
    Add,
    Subtract,
    Multiply,
}
/// Index of a vertex group; added when missing.
pub fn vertex_group(m: &mut Mesh, name: &str) -> u32 {
    m.vertex_groups.iter().position(|g| g == name).unwrap_or_else(|| {
        m.vertex_groups.push(name.into());
        m.vertex_groups.len() - 1
    }) as u32
}
/// Weights of all vertices in a group (0 where it has none).
pub fn group_weights(m: &Mesh, group: u32) -> Vec<f32> {
    (0..m.vert_count()).map(|v| m.deform.weight(v, group)).collect()
}
/// Change weights of vertices in one group; 0 stays in the group, `None` takes the vertex out.
pub fn set_weights(m: &mut Mesh, group: u32, weights: impl IntoIterator<Item = (u32, Option<f32>)>, mode: WeightMode) {
    let mut rows = m.deform.to_rows(m.vert_count());
    for (v, w) in weights {
        let row = &mut rows[v as usize];
        let at = row.iter().position(|x| x.group == group);
        let Some(w) = w else {
            at.map(|i| row.remove(i));
            continue;
        };
        let old = at.map_or(0.0, |i| row[i].weight);
        let new = match mode {
            WeightMode::Replace => w,
            WeightMode::Add => old + w,
            WeightMode::Subtract => old - w,
            WeightMode::Multiply => old * w,
        }
        .clamp(0.0, 1.0);
        match at {
            Some(i) => row[i].weight = new,
            None => row.push(VertWeight { group, weight: new }),
        }
    }
    m.deform = if rows.iter().all(|r| r.is_empty()) { Deform::default() } else { Deform::from_rows(&rows) };
}
/// Delete a vertex group.
pub fn remove_group(m: &mut Mesh, group: u32) {
    m.vertex_groups.remove(group as usize);
    let rows: Vec<Vec<VertWeight>> = (0..m.vert_count()).map(|v| m.deform.of(v).iter().filter(|w| w.group != group).map(|w| VertWeight { group: w.group - (w.group > group) as u32, ..*w }).collect()).collect();
    m.deform = if rows.iter().all(|r| r.is_empty()) { Deform::default() } else { Deform::from_rows(&rows) };
}
/// Make the weights of every flagged vertex add up to 1, keeping at most `limit` groups (0 = all).
pub fn normalize_weights(m: &mut Mesh, verts: &[bool], limit: usize) {
    let mut rows = m.deform.to_rows(m.vert_count());
    for r in rows.iter_mut().zip(verts).filter(|r| *r.1).map(|r| r.0) {
        if limit > 0 && r.len() > limit {
            r.sort_by(|a, b| b.weight.total_cmp(&a.weight));
            r.truncate(limit);
            r.sort_by_key(|w| w.group);
        }
        let sum: f32 = r.iter().map(|w| w.weight).sum();
        if sum > 0.0 {
            r.iter_mut().for_each(|w| w.weight /= sum);
        }
    }
    m.deform = Deform::from_rows(&rows);
}
/// Average weights with the neighbours.
pub fn smooth_weights(m: &mut Mesh, group: u32, verts: &[bool], factor: f32, iterations: u32) {
    let mut w = group_weights(m, group);
    let near = {
        let t = Topo::new(m);
        let e = t.vert_edges();
        (0..m.vert_count() as u32).map(|v| e[v as usize].iter().map(|x| t.across(*x, v)).collect::<Vec<u32>>()).collect::<Vec<_>>()
    };
    for _ in 0..iterations.min(1000) {
        w = (0..w.len()).into_par_iter().map(|v| if verts[v] && !near[v].is_empty() { let a = near[v].iter().map(|n| w[*n as usize]).sum::<f32>() / near[v].len() as f32; w[v] + (a - w[v]) * factor } else { w[v] }).collect();
    }
    let new: Vec<(u32, Option<f32>)> = (0..w.len()).filter(|v| verts[*v]).map(|v| (v as u32, (w[v] > 1e-4).then_some(w[v]))).collect();
    set_weights(m, group, new, WeightMode::Replace);
}

/// Vertex positions with shape keys at these values: basis plus every key's offset times its value.
pub fn mix_shape_keys(m: &Mesh, value: impl Fn(&str) -> f32) -> Vec<Vec3> {
    let mut out = m.positions.to_vec();
    let Some(basis) = m.shape_keys.first().filter(|k| k.positions.len() == out.len()) else { return out };
    for k in m.shape_keys[1..].iter().filter(|k| k.positions.len() == basis.positions.len()) {
        let v = value(&k.name);
        if v != 0.0 {
            out.par_iter_mut().zip(k.positions.par_iter().zip(basis.positions.par_iter())).with_min_len(1 << 14).for_each(|(o, (p, b))| *o += (*p - *b) * v);
        }
    }
    out
}
/// Add a shape key with these positions (the current shape when `None`), after making the basis.
/// Returns its index.
pub fn add_shape_key(m: &mut Mesh, name: &str, positions: Option<Vec<Vec3>>) -> usize {
    if m.shape_keys.is_empty() {
        m.shape_keys.push(ShapeKey { name: if name == "Basis" { "Base" } else { "Basis" }.into(), positions: m.positions.clone() });
    }
    m.primitive = None;
    m.shape_keys.push(ShapeKey { name: name.into(), positions: positions.map_or_else(|| m.positions.clone(), Into::into) });
    m.shape_keys.len() - 1
}
