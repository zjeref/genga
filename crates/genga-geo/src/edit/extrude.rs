//! Pulling new geometry out of a surface: extrude and spin.

use super::*;

/// How far and where an extrusion goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pull {
    /// each connected region along its average normal
    Normal(f32),
    /// every vertex along its own normal, so walls get an even thickness
    Even(f32),
    /// everything by the same vector
    Offset(Vec3),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extrude {
    /// for all steps together
    pub pull: Pull,
    pub steps: u32,
    /// size of each new ring compared with the one before
    pub scale: f32,
}
impl Extrude {
    pub fn new(pull: Pull) -> Extrude {
        Extrude { pull, steps: 1, scale: 1.0 }
    }
}

/// Per vertex, how to move so that every given face around it moves outwards by exactly 1 (as well as
/// that can be done). Zero for vertices without such faces.
pub fn even_normals(m: &Mesh, faces: impl Iterator<Item = u32>) -> Vec<Vec3> {
    normals_at(m, faces, true)
}
/// The same, or without `even` the average direction with a length of 1.
pub(super) fn normals_at(m: &Mesh, faces: impl Iterator<Item = u32>, even: bool) -> Vec<Vec3> {
    #[derive(Clone, Copy, Default)]
    struct Sum {
        a: [f32; 6],
        n: Vec3,
        w: f32,
    }
    let mut sums = vec![Sum::default(); m.vert_count()];
    let list: Vec<u32> = faces.collect();
    for f in &list {
        let r = m.face_verts(*f as usize);
        let n = m.face_normal_raw(*f as usize).normalize_or_zero();
        for i in 0..r.len() {
            let w = corner_angle(m, r, i);
            let s = &mut sums[r[i] as usize];
            for (k, x) in [n.x * n.x, n.x * n.y, n.x * n.z, n.y * n.y, n.y * n.z, n.z * n.z].into_iter().enumerate() {
                s.a[k] += x * w;
            }
            s.n += n * w;
            s.w += w;
        }
    }
    let mut low = vec![1.0f32; m.vert_count()];
    let dirs: Vec<Vec3> = sums.iter().map(|s| s.n.normalize_or_zero()).collect();
    if !even {
        return dirs;
    }
    for f in &list {
        let n = m.face_normal_raw(*f as usize).normalize_or_zero();
        for v in m.face_verts(*f as usize) {
            low[*v as usize] = low[*v as usize].min(n.dot(dirs[*v as usize]));
        }
    }
    (0..sums.len())
        .map(|v| {
            let (s, d) = (sums[v], dirs[v]);
            if s.w <= 0.0 || d == Vec3::ZERO {
                return Vec3::ZERO;
            }
            if low[v] > 0.99999 {
                return d;
            }
            if low[v] < 0.1 {
                // folded back on itself: there is no even answer
                return d;
            }
            // least squares for "offset . normal = 1", leaning towards the average direction
            let l = 1e-4 * s.w;
            let lean = d * (s.w / s.n.length());
            let a = Mat3::from_cols(vec3(s.a[0] + l, s.a[1], s.a[2]), vec3(s.a[1], s.a[3] + l, s.a[4]), vec3(s.a[2], s.a[4], s.a[5] + l));
            let x = a.inverse() * (s.n + lean * l);
            if x.is_finite() { x.clamp_length_max(5.0) } else { d }
        })
        .collect()
}
pub(super) fn corner_angle(m: &Mesh, face: &[u32], i: usize) -> f32 {
    let k = face.len();
    let p = m.positions[face[i] as usize];
    let a = (m.positions[face[(i + k - 1) % k] as usize] - p).normalize_or_zero();
    let b = (m.positions[face[(i + 1) % k] as usize] - p).normalize_or_zero();
    a.dot(b).clamp(-1.0, 1.0).acos()
}

/// Pull out faces as one region, plus edges and vertices that belong to none of them. Boundary edges
/// get walls, faces inside disappear, a region that is a whole surface gets a back side.
pub fn extrude_region(m: &Mesh, faces: &[u32], edges: &[u32], verts: &[u32], o: &Extrude) -> Result<Edited> {
    let sel = mask(m.face_count(), faces);
    let mut u = Union::new(m.vert_count());
    let mut used = vec![false; m.vert_count()];
    for f in 0..m.face_count() {
        if sel[f] {
            let r = m.face_verts(f);
            r.iter().for_each(|v| {
                used[*v as usize] = true;
                u.join(r[0], *v);
            });
        }
    }
    let extra = edges.iter().any(|e| m.edges[*e as usize].iter().any(|v| !used[*v as usize])) || verts.iter().any(|v| !used[*v as usize]);
    edges.iter().for_each(|e| {
        let [a, b] = m.edges[*e as usize];
        u.join(a, b);
        (used[a as usize], used[b as usize]) = (true, true);
    });
    verts.iter().for_each(|v| used[*v as usize] = true);
    let (group, n) = u.groups();
    // direction of every region: by area for faces, else from the surface around the edges and vertices
    let mut dir = vec![Vec3::ZERO; n];
    let mut area = vec![0f32; n];
    for f in (0..m.face_count()).filter(|f| sel[*f]) {
        let a = m.face_normal_raw(f);
        let g = group[m.face_verts(f)[0] as usize] as usize;
        dir[g] += a;
        area[g] += a.length();
    }
    let normals = if extra || faces.is_empty() { surface_normals(m) } else { vec![] };
    if !normals.is_empty() {
        for v in (0..m.vert_count()).filter(|v| used[*v]) {
            let g = group[v] as usize;
            if area[g] == 0.0 {
                dir[g] += normals[v];
            }
        }
    }
    let mut even = vec![];
    let step = match o.pull {
        Pull::Offset(v) => v,
        _ => Vec3::ZERO,
    };
    let d = match o.pull {
        Pull::Normal(d) | Pull::Even(d) => d,
        _ => 0.0,
    };
    if d != 0.0 {
        even = even_normals(m, faces.iter().copied());
        if !normals.is_empty() {
            for v in (0..m.vert_count()).filter(|v| used[*v]) {
                even[v] = if even[v] == Vec3::ZERO { normals[v] } else { even[v] };
            }
        }
        if let Some(v) = (0..m.vert_count()).find(|v| used[*v] && even[*v] == Vec3::ZERO && dir[group[*v] as usize].length() < 1e-9) {
            return Err(Error::invalid(format!("vertex {v} belongs to no face, so it has no normal to extrude along; pass \"offset\": [x, y, z]")));
        }
    }
    // a closed or folded region has no average direction: pull along the normals instead
    let folded: Vec<bool> = (0..n).map(|g| matches!(o.pull, Pull::Even(_)) || area[g] > 0.0 && dir[g].length() < 0.05 * area[g]).collect();
    let steps = o.steps.clamp(1, 10_000);
    let mut middle = vec![(Vec3::ZERO, 0f32); n];
    for v in (0..m.vert_count()).filter(|v| used[*v]) {
        let c = &mut middle[group[v] as usize];
        *c = (c.0 + m.positions[v], c.1 + 1.0);
    }
    let place = |v: u32, k: u32| {
        let g = group[v as usize] as usize;
        let (p, t) = (m.positions[v as usize], k as f32 / steps as f32);
        let move_ = if d == 0.0 { step } else if folded[g] { even[v as usize] * d } else { dir[g].normalize_or_zero() * d };
        let c = middle[g].0 / middle[g].1.max(1.0);
        c + (p - c) * o.scale.powi(k as i32) + move_ * t
    };
    // a surface pulled against its normals would come out inside out
    let against = |v: u32| if d != 0.0 { d < 0.0 } else { step.dot(dir[group[v as usize] as usize]) < 0.0 };
    Ok(sweep(m, &sel, edges, verts, steps, false, &place, &against))
}

/// Vertex normals; zero where there is no face.
fn surface_normals(m: &Mesh) -> Vec<Vec3> {
    let mut used = vec![false; m.vert_count()];
    m.corner_verts.iter().for_each(|v| used[*v as usize] = true);
    let mut n = m.vert_normals();
    n.iter_mut().zip(used).filter(|(_, u)| !u).for_each(|(n, _)| *n = Vec3::ZERO);
    n
}

/// Sweep a region through `layers` copies; `place(v, k)` is where vertex `v` is in layer `k`. `close`:
/// the last layer is the first one again. A whole surface comes out turned around where `against` holds.
#[allow(clippy::too_many_arguments)]
fn sweep(m: &Mesh, sel: &[bool], edges: &[u32], verts: &[u32], layers: u32, close: bool, place: &dyn Fn(u32, u32) -> Vec3, against: &dyn Fn(u32) -> bool) -> Edited {
    let t = Topo::new(m);
    let mut b = Build::new(m);
    b.fresh = true;
    let ec = t.edge_corners();
    let region = |e: u32| ec[e as usize].iter().filter(|c| sel[t.face_of(**c) as usize]).count();
    // whole surfaces keep a back side
    let (island, islands) = face_islands(&t, |_| true);
    let mut whole = vec![true; islands];
    (0..m.face_count()).filter(|f| !sel[*f]).for_each(|f| whole[island[f] as usize] = false);
    let back = |f: usize| whole[island[f] as usize] && !close;

    // vertices that must be copied, and those that just move along
    const MOVE: u8 = 1;
    const COPY: u8 = 2;
    let mut state = vec![0u8; m.vert_count()];
    for f in (0..m.face_count()).filter(|f| sel[*f]) {
        let s = if back(f) || close { COPY } else { MOVE };
        m.face_verts(f).iter().for_each(|v| state[*v as usize] |= s);
    }
    for f in (0..m.face_count()).filter(|f| !sel[*f]) {
        m.face_verts(f).iter().for_each(|v| if state[*v as usize] != 0 { state[*v as usize] |= COPY });
    }
    for e in 0..m.edge_count() as u32 {
        // open borders of the region, and wires that hang on it
        let r = region(e);
        if r == 1 || ec[e as usize].is_empty() {
            m.edges[e as usize].iter().for_each(|v| if state[*v as usize] != 0 || r == 1 { state[*v as usize] |= COPY });
        }
    }
    edges.iter().filter(|e| region(**e) == 0).for_each(|e| m.edges[*e as usize].iter().for_each(|v| state[*v as usize] |= COPY));
    verts.iter().for_each(|v| if state[*v as usize] == 0 { state[*v as usize] = COPY });

    let mut ids = vec![NONE; m.vert_count()];
    for v in 0..m.vert_count() as u32 {
        if state[v as usize] & COPY != 0 {
            ids[v as usize] = b.vert(place(v, 1), Src::copy(v));
            for k in 2..=layers {
                if !(close && k == layers) {
                    b.vert(place(v, k), Src::copy(v));
                }
            }
        } else if state[v as usize] == MOVE {
            b.set_position(v, place(v, layers));
        }
    }
    let at = |v: u32, k: u32| if k == 0 || ids[v as usize] == NONE || close && k == layers { v } else { ids[v as usize] + k - 1 };
    let top = |v: u32| at(v, layers);

    let turned = |f: usize| back(f) && against(m.face_verts(f)[0]);
    let mut turn = vec![];
    let mut tops = vec![];
    for f in (0..m.face_count()).filter(|f| sel[*f]) {
        if close {
            b.kill_face(f as u32);
            continue;
        }
        if m.face_verts(f).iter().all(|v| state[*v as usize] == MOVE) {
            tops.push(f as u32);
            continue;
        }
        b.kill_face(f as u32);
        if back(f) {
            let x = b.face(f as u32, m.face_range(f).rev().map(|c| (m.corner_verts[c], Src::copy(c as u32))));
            if turned(f) {
                turn.push(x);
            }
        }
        b.fresh = false;
        tops.push(b.copy_face(f as u32, top));
        if turned(f) {
            turn.push(*tops.last().unwrap());
        }
        b.fresh = true;
    }
    let mut wall = |b: &mut Build, f: u32, (x, sx): (u32, Src), (y, sy): (u32, Src)| {
        for k in 0..layers {
            let w = b.face(f, [(at(x, k), sx), (at(y, k), sy), (at(y, k + 1), sy), (at(x, k + 1), sx)]);
            if f != NONE && sel[f as usize] && turned(f as usize) {
                turn.push(w);
            }
        }
    };
    for e in 0..m.edge_count() as u32 {
        let r = region(e);
        if r == 0 {
            continue;
        }
        if r == 1 {
            let c = *ec[e as usize].iter().find(|c| sel[t.face_of(**c) as usize]).unwrap();
            let n = t.next(c);
            wall(&mut b, t.face_of(c), (m.corner_verts[c as usize], Src::copy(c)), (m.corner_verts[n as usize], Src::copy(n)));
        }
        let [x, y] = m.edges[e as usize];
        for k in if r == 1 { 1..=layers } else { layers..=layers } {
            b.style(at(x, k), at(y, k), e);
        }
    }
    // loose edges run the same way along each chain, borders fit the face beside them
    let extra: Vec<u32> = edges.iter().copied().filter(|e| region(*e) == 0).collect();
    let mut along: std::collections::HashMap<u32, (u32, u32)> = Default::default();
    for c in chains(m, &extra) {
        for (i, e) in c.edges.iter().enumerate() {
            let (x, y) = (c.verts[i], c.verts[(i + 1) % c.verts.len()]);
            along.insert(*e, (y, x));
        }
        // turn the whole chain so that it fits most of the faces beside it
        let fit: i32 = c.edges.iter().map(|e| if let [k] = ec[*e as usize] { if m.corner_verts[k as usize] == along[e].0 { -1 } else { 1 } } else { 0 }).sum();
        if fit < 0 {
            c.edges.iter().for_each(|e| { let (x, y) = along[e]; along.insert(*e, (y, x)); });
        }
    }
    let mut top_edges = vec![];
    for e in &extra {
        let (x, y) = along[e];
        let (mut f, mut sx, mut sy) = (NONE, Src::DEFAULT, Src::DEFAULT);
        if let Some(c) = ec[*e as usize].first() {
            f = t.face_of(*c);
            let n = t.next(*c);
            let (p, q) = (Src::copy(*c), Src::copy(n));
            (sx, sy) = if m.corner_verts[*c as usize] == x { (p, q) } else { (q, p) };
        }
        wall(&mut b, f, (x, sx), (y, sy));
        (1..=layers).for_each(|k| b.style(at(x, k), at(y, k), *e));
        top_edges.push((top(x), top(y)));
    }
    let mut on_edge = vec![false; m.vert_count()];
    extra.iter().for_each(|e| m.edges[*e as usize].iter().for_each(|v| on_edge[*v as usize] = true));
    let mut top_verts = vec![];
    for v in verts {
        let v = *v;
        if state[v as usize] & COPY == 0 || on_edge[v as usize] || t.vert_corners()[v as usize].iter().any(|c| sel[t.face_of(*c) as usize]) {
            continue;
        }
        (0..layers).for_each(|k| b.edge(at(v, k), at(v, k + 1), NONE));
        top_verts.push(top(v));
    }
    let r = b.finish();
    let turn: Vec<u32> = turn.into_iter().filter(|f| *f != NONE).map(|f| r.faces[f as usize]).collect();
    let mut out = Edited::new(if turn.is_empty() { r.mesh } else { flip(&r.mesh, &turn) });
    out.faces = tops.into_iter().map(|f| r.faces[f as usize]).filter(|f| *f != NONE).collect();
    out.verts = top_verts.iter().map(|v| r.verts[*v as usize]).collect();
    if !top_edges.is_empty() {
        let t = Topo::new(&out.mesh);
        out.edges = top_edges.iter().filter_map(|(x, y)| t.find_edge(r.verts[*x as usize], r.verts[*y as usize])).collect();
    }
    out
}

/// Pull out every face by itself.
pub fn extrude_faces(m: &Mesh, faces: &[u32], o: &Extrude) -> Edited {
    let mut b = Build::new(m);
    b.fresh = true;
    let steps = o.steps.clamp(1, 10_000);
    let mut tops = vec![];
    for f in faces {
        let r = m.face_range(*f as usize);
        let v = m.face_verts(*f as usize);
        let c = m.face_center(*f as usize);
        let n = m.face_normal_raw(*f as usize).normalize_or(Vec3::Z);
        let pull = match o.pull {
            Pull::Normal(d) | Pull::Even(d) => n * d,
            Pull::Offset(v) => v,
        };
        b.kill_face(*f);
        let mut ring: Vec<u32> = v.to_vec();
        for k in 1..=steps {
            let next: Vec<u32> = v.iter().map(|v| { let p = m.positions[*v as usize]; b.vert(c + (p - c) * o.scale.powi(k as i32) + pull * (k as f32 / steps as f32), Src::copy(*v)) }).collect();
            for i in 0..v.len() {
                let j = (i + 1) % v.len();
                let (si, sj) = (Src::copy((r.start + i) as u32), Src::copy((r.start + j) as u32));
                b.face(*f, [(ring[i], si), (ring[j], sj), (next[j], sj), (next[i], si)]);
                b.style(next[i], next[j], m.corner_edges[r.start + i]);
            }
            ring = next;
        }
        b.fresh = false;
        tops.push(b.face(*f, ring.iter().enumerate().map(|(i, v)| (*v, Src::copy((r.start + i) as u32)))));
        b.fresh = true;
    }
    let r = b.finish();
    Edited::faces(r, tops)
}

/// Turn a profile around an axis (lathe). Selected faces, edges or vertices are swept through `steps`
/// copies over `angle` (radians); a full turn closes. Points on the axis are joined.
#[allow(clippy::too_many_arguments)]
pub fn spin(m: &Mesh, faces: &[u32], edges: &[u32], verts: &[u32], center: Vec3, axis: Vec3, angle: f32, steps: u32) -> Result<Edited> {
    let axis = axis.try_normalize().ok_or_else(|| Error::invalid("the spin axis has no length; pass for example \"z\" or [0, 0, 1]"))?;
    let steps = steps.clamp(1, 100_000);
    let full = angle.abs() > std::f32::consts::TAU - 1e-4;
    if full && steps < 3 {
        return Err(Error::invalid("a full turn needs at least 3 steps"));
    }
    let sel = mask(m.face_count(), faces);
    let angle = angle.clamp(-std::f32::consts::TAU, std::f32::consts::TAU);
    let place = |v: u32, k: u32| center + Quat::from_axis_angle(axis, angle * k as f32 / steps as f32) * (m.positions[v as usize] - center);
    let out = sweep(m, &sel, edges, verts, steps, full, &place, &|_| false);
    // copies of a point on the axis fall together
    let size = m.bounds().size().max_element().max(1e-6);
    let near_axis: Vec<bool> = out.mesh.positions.iter().map(|p| { let d = *p - center; (d - axis * d.dot(axis)).length() < size * 1e-5 }).collect();
    let target = close_verts(&out.mesh, &near_axis, size * 2e-5);
    let mut out = if target.iter().enumerate().any(|(v, t)| *t != v as u32) {
        let mut w = weld(&out.mesh, &target, &[]);
        w.verts.clear();
        w
    } else {
        out
    };
    if !faces.is_empty() {
        // a solid must not come out inside out, whichever way it was turned
        let bad = inside_out(&out.mesh);
        if !bad.is_empty() {
            out.mesh = flip(&out.mesh, &bad);
        }
    } else if !out.mesh.face_offsets.is_empty() {
        // walls made from loose edges may face the axis
        let t = Topo::new(m);
        if edges.iter().all(|e| t.edge_valence(*e) == 0) {
            let new: Vec<bool> = (0..out.mesh.face_count()).map(|f| f >= m.face_count()).collect();
            let inward: f32 = (0..out.mesh.face_count()).filter(|f| new[*f]).map(|f| { let d = out.mesh.face_center(f) - center; out.mesh.face_normal_raw(f).dot(d - axis * d.dot(axis)) }).sum();
            if inward < 0.0 {
                out.mesh = flip(&out.mesh, &indices(&new));
            }
        }
    }
    if full {
        // there is no end to go on from: everything that was swept is the result
        out.faces = ((m.face_count() - faces.len()) as u32..out.mesh.face_count() as u32).collect();
    }
    Ok(out)
}
/// Copies of the selection around an axis, not connected to each other. The first copy is the original.
#[allow(clippy::too_many_arguments)]
pub fn spin_copies(m: &Mesh, faces: &[u32], edges: &[u32], verts: &[u32], center: Vec3, axis: Vec3, angle: f32, steps: u32) -> Result<Edited> {
    let axis = axis.try_normalize().ok_or_else(|| Error::invalid("the spin axis has no length; pass for example \"z\" or [0, 0, 1]"))?;
    let steps = steps.clamp(1, 100_000);
    let full = angle.abs() > std::f32::consts::TAU - 1e-4;
    let turns: Vec<Affine3A> = (1..=steps - full as u32).map(|k| Affine3A::from_translation(center) * Affine3A::from_quat(Quat::from_axis_angle(axis, angle * k as f32 / steps as f32)) * Affine3A::from_translation(-center)).collect();
    Ok(duplicate(m, faces, edges, verts, &turns))
}
