//! Copying and separating parts: duplicate, split, extract, symmetrize.

use super::*;

/// Put two meshes with the same kinds of attributes (made from one mesh) into one.
pub(super) fn concat(a: &Mesh, b: &Mesh) -> Mesh {
    fn cat<T: Copy + Default>(x: &Buf<T>, nx: usize, y: &Buf<T>, ny: usize) -> Buf<T> {
        if x.is_empty() && y.is_empty() {
            return Buf::new();
        }
        let mut v = Vec::with_capacity(nx + ny);
        v.extend_from_slice(x);
        v.resize(nx, T::default());
        v.extend_from_slice(y);
        v.resize(nx + ny, T::default());
        v.into()
    }
    let (av, ae, af, ac) = (a.vert_count(), a.edge_count(), a.face_count(), a.corner_count());
    let (bv, be, bf, bc) = (b.vert_count(), b.edge_count(), b.face_count(), b.corner_count());
    if af == 0 && av == 0 {
        return b.clone();
    }
    let shift = |x: &Buf<u32>, y: &Buf<u32>, by: usize| -> Buf<u32> { x.iter().copied().chain(y.iter().map(|i| i + by as u32)).collect() };
    let n = |d: Domain| match d {
        Domain::Point => (av, bv),
        Domain::Edge => (ae, be),
        Domain::Face => (af, bf),
        Domain::Corner => (ac, bc),
    };
    let mut offsets: Vec<u32> = a.face_offsets.to_vec();
    if offsets.is_empty() {
        offsets.push(0);
    }
    offsets.extend(b.face_offsets.iter().skip(1).map(|o| o + ac as u32));
    let normals = |m: &Mesh| if m.corner_normals.is_empty() { corner_normals(m).into() } else { m.corner_normals.clone() };
    Mesh {
        levels: None,
        primitive: None,
        positions: cat(&a.positions, av, &b.positions, bv),
        edges: a.edges.iter().copied().chain(b.edges.iter().map(|e| e.map(|v| v + av as u32))).collect(),
        face_offsets: if af + bf == 0 { Buf::new() } else { offsets.into() },
        corner_verts: shift(&a.corner_verts, &b.corner_verts, av),
        corner_edges: shift(&a.corner_edges, &b.corner_edges, ae),
        face_material: cat(&a.face_material, af, &b.face_material, bf),
        face_smooth: cat(&a.face_smooth, af, &b.face_smooth, bf),
        edge_sharp: cat(&a.edge_sharp, ae, &b.edge_sharp, be),
        edge_seam: cat(&a.edge_seam, ae, &b.edge_seam, be),
        edge_crease: cat(&a.edge_crease, ae, &b.edge_crease, be),
        edge_bevel_weight: cat(&a.edge_bevel_weight, ae, &b.edge_bevel_weight, be),
        corner_normals: if a.corner_normals.is_empty() && b.corner_normals.is_empty() { Buf::new() } else { cat(&normals(a), ac, &normals(b), bc) },
        uv_maps: a.uv_maps.iter().zip(&b.uv_maps).map(|(x, y)| UvMap { name: x.name.clone(), data: cat(&x.data, ac, &y.data, bc) }).collect(),
        active_uv: a.active_uv,
        colors: a.colors.iter().zip(&b.colors).map(|(x, y)| ColorAttribute { name: x.name.clone(), domain: x.domain, data: cat(&x.data, n(x.domain).0, &y.data, n(x.domain).1) }).collect(),
        active_color: a.active_color,
        vertex_groups: a.vertex_groups.clone(),
        deform: if a.deform.is_empty() && b.deform.is_empty() {
            Deform::default()
        } else {
            let mut rows = a.deform.to_rows(av);
            rows.extend(b.deform.to_rows(bv));
            Deform::from_rows(&rows)
        },
        shape_keys: a.shape_keys.iter().zip(&b.shape_keys).map(|(x, y)| ShapeKey { name: x.name.clone(), positions: cat(&x.positions, av, &y.positions, bv) }).collect(),
        vert_select: Buf::new(),
        edge_select: Buf::new(),
        face_select: Buf::new(),
        attributes: a
            .attributes
            .iter()
            .zip(&b.attributes)
            .map(|(x, y)| {
                let (p, q) = n(x.domain);
                let data = match (&x.data, &y.data) {
                    (AttributeData::Float(x), AttributeData::Float(y)) => AttributeData::Float(cat(x, p, y, q)),
                    (AttributeData::Int(x), AttributeData::Int(y)) => AttributeData::Int(cat(x, p, y, q)),
                    (AttributeData::Vector(x), AttributeData::Vector(y)) => AttributeData::Vector(cat(x, p, y, q)),
                    (AttributeData::Color(x), AttributeData::Color(y)) => AttributeData::Color(cat(x, p, y, q)),
                    _ => x.data.clone(),
                };
                Attribute { name: x.name.clone(), domain: x.domain, data }
            })
            .collect(),
        materials: a.materials.clone(),
    }
}

/// Copy faces, edges and vertices as loose parts, once per transform. The copies are the result.
pub fn duplicate(m: &Mesh, faces: &[u32], edges: &[u32], verts: &[u32], place: &[Affine3A]) -> Edited {
    let mut b = Build::new(m);
    b.fresh = true;
    let (mut out, mut lone) = (vec![], vec![]);
    let t = Topo::new(m);
    let mut in_face = vec![false; m.edge_count()];
    faces.iter().for_each(|f| m.corner_edges[m.face_range(*f as usize)].iter().for_each(|e| in_face[*e as usize] = true));
    let in_edges = mask(m.edge_count(), edges);
    let mut new_edges = vec![];
    for x in place {
        let mirror = x.matrix3.determinant() < 0.0;
        let mut ids = vec![NONE; m.vert_count()];
        let mut id = |b: &mut Build, v: u32| {
            if ids[v as usize] == NONE {
                ids[v as usize] = b.vert(x.transform_point3(m.positions[v as usize]), Src::copy(v));
            }
            ids[v as usize]
        };
        b.fresh = *x != Affine3A::from_translation(x.translation.into());
        for f in faces {
            let mut c: Vec<(u32, Src)> = m.face_range(*f as usize).map(|c| (id(&mut b, m.corner_verts[c]), Src::copy(c as u32))).collect();
            if mirror {
                c.reverse();
            }
            out.push(b.face(*f, c));
        }
        for (e, [p, q]) in m.edges.iter().enumerate().filter(|(e, _)| in_face[*e]) {
            let (p, q) = (id(&mut b, *p), id(&mut b, *q));
            b.style(p, q, e as u32);
        }
        for e in edges.iter().filter(|e| !in_face[**e as usize]) {
            let [p, q] = m.edges[*e as usize].map(|v| id(&mut b, v));
            b.edge(p, q, *e);
            new_edges.push((p, q));
        }
        for v in verts {
            let had = t.vert_edges()[*v as usize].iter().any(|e| in_face[*e as usize] || in_edges[*e as usize]);
            if !had {
                lone.push(id(&mut b, *v));
            }
        }
    }
    let r = b.finish();
    let mut res = Edited::new(r.mesh);
    res.faces = out.into_iter().map(|f| r.faces[f as usize]).filter(|f| *f != NONE).collect();
    res.verts = lone.into_iter().map(|v| r.verts[v as usize]).collect();
    if !new_edges.is_empty() {
        let t = Topo::new(&res.mesh);
        res.edges = new_edges.into_iter().filter_map(|(p, q)| t.find_edge(r.verts[p as usize], r.verts[q as usize])).collect();
    }
    res
}

/// Disconnect faces from the rest: borders are doubled, nothing moves.
pub fn split_faces(m: &Mesh, faces: &[u32]) -> Edited {
    let sel = mask(m.face_count(), faces);
    let mut outside = vec![false; m.vert_count()];
    (0..m.face_count()).filter(|f| !sel[*f]).for_each(|f| m.face_verts(f).iter().for_each(|v| outside[*v as usize] = true));
    let mut b = Build::new(m);
    let mut ids = vec![NONE; m.vert_count()];
    let mut out = vec![];
    for f in faces {
        let r = m.face_range(*f as usize);
        if !r.clone().any(|c| outside[m.corner_verts[c] as usize]) {
            out.push(*f);
            continue;
        }
        let mut id = |b: &mut Build, v: u32| {
            if !outside[v as usize] {
                return v;
            }
            if ids[v as usize] == NONE {
                ids[v as usize] = b.copy_vert(v);
            }
            ids[v as usize]
        };
        let c: Vec<(u32, Src)> = r.clone().map(|c| (id(&mut b, m.corner_verts[c]), Src::copy(c as u32))).collect();
        for (i, x) in r.enumerate() {
            b.style(c[i].0, c[(i + 1) % c.len()].0, m.corner_edges[x]);
        }
        b.kill_face(*f);
        out.push(b.face(*f, c));
    }
    Edited::faces(b.finish(), out)
}

/// A mesh of only these faces, wires and loose vertices.
pub fn extract(m: &Mesh, faces: &[u32], edges: &[u32], verts: &[u32]) -> Mesh {
    let mut b = Build::new(m);
    let keep = mask(m.face_count(), faces);
    let mut used = mask(m.vert_count(), verts);
    let mut wire = mask(m.edge_count(), edges);
    faces.iter().for_each(|f| m.face_range(*f as usize).for_each(|c| {
        used[m.corner_verts[c] as usize] = true;
        wire[m.corner_edges[c] as usize] = true;
    }));
    edges.iter().for_each(|e| m.edges[*e as usize].iter().for_each(|v| used[*v as usize] = true));
    (0..m.face_count()).filter(|f| !keep[*f]).for_each(|f| b.kill_face(f as u32));
    (0..m.edge_count()).filter(|e| !wire[*e]).for_each(|e| b.kill_edge(e as u32));
    (0..m.vert_count()).filter(|v| !used[*v]).for_each(|v| b.kill_vert(v as u32));
    b.keep_wire = true;
    b.keep_verts = true;
    b.finish().mesh
}
/// Connected parts as separate meshes, biggest first.
pub fn loose_parts(m: &Mesh) -> Vec<Mesh> {
    let (group, n) = vert_islands(m);
    // sorting faces, edges and vertices by part once keeps this linear in the number of parts too
    let faces = Rows::build(n, (0..m.face_count() as u32).map(|f| (group[m.face_verts(f as usize)[0] as usize], f)));
    let edges = Rows::build(n, (0..m.edge_count() as u32).map(|e| (group[m.edges[e as usize][0] as usize], e)));
    let verts = Rows::build(n, (0..m.vert_count() as u32).map(|v| (group[v as usize], v)));
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|i| std::cmp::Reverse(verts[*i].len()));
    order.into_iter().map(|i| pick(m, &faces[i], &edges[i], &verts[i])).collect()
}
/// Copy whole parts out without looking at the rest of the mesh.
fn pick(m: &Mesh, faces: &[u32], edges: &[u32], verts: &[u32]) -> Mesh {
    fn at<T: Copy>(x: &Buf<T>, i: &[u32]) -> Buf<T> {
        if x.is_empty() { Buf::new() } else { i.iter().map(|i| x[*i as usize]).collect() }
    }
    // indices ascend, so the new number is the place in the list
    let find = |list: &[u32], i: u32| list.binary_search(&i).unwrap() as u32;
    let corners: Vec<u32> = faces.iter().flat_map(|f| m.face_range(*f as usize).map(|c| c as u32)).collect();
    let mut offsets = vec![0u32];
    faces.iter().for_each(|f| offsets.push(offsets.last().unwrap() + m.face_range(*f as usize).len() as u32));
    let of = |d: Domain| match d {
        Domain::Point => verts,
        Domain::Edge => edges,
        Domain::Face => faces,
        Domain::Corner => &corners,
    };
    Mesh {
        levels: None,
        primitive: None,
        positions: at(&m.positions, verts),
        edges: edges.iter().map(|e| m.edges[*e as usize].map(|v| find(verts, v))).collect(),
        face_offsets: if faces.is_empty() { Buf::new() } else { offsets.into() },
        corner_verts: corners.iter().map(|c| find(verts, m.corner_verts[*c as usize])).collect(),
        corner_edges: corners.iter().map(|c| find(edges, m.corner_edges[*c as usize])).collect(),
        face_material: at(&m.face_material, faces),
        face_smooth: at(&m.face_smooth, faces),
        edge_sharp: at(&m.edge_sharp, edges),
        edge_seam: at(&m.edge_seam, edges),
        edge_crease: at(&m.edge_crease, edges),
        edge_bevel_weight: at(&m.edge_bevel_weight, edges),
        corner_normals: at(&m.corner_normals, &corners),
        uv_maps: m.uv_maps.iter().map(|u| UvMap { name: u.name.clone(), data: at(&u.data, &corners) }).collect(),
        active_uv: m.active_uv,
        colors: m.colors.iter().map(|c| ColorAttribute { name: c.name.clone(), domain: c.domain, data: at(&c.data, of(c.domain)) }).collect(),
        active_color: m.active_color,
        vertex_groups: m.vertex_groups.clone(),
        deform: if m.deform.is_empty() { Deform::default() } else { Deform::from_rows(&verts.iter().map(|v| m.deform.of(*v as usize).to_vec()).collect::<Vec<_>>()) },
        shape_keys: m.shape_keys.iter().map(|k| ShapeKey { name: k.name.clone(), positions: at(&k.positions, verts) }).collect(),
        vert_select: Buf::new(),
        edge_select: Buf::new(),
        face_select: Buf::new(),
        attributes: m
            .attributes
            .iter()
            .map(|a| Attribute {
                name: a.name.clone(),
                domain: a.domain,
                data: match &a.data {
                    AttributeData::Float(d) => AttributeData::Float(at(d, of(a.domain))),
                    AttributeData::Int(d) => AttributeData::Int(at(d, of(a.domain))),
                    AttributeData::Vector(d) => AttributeData::Vector(at(d, of(a.domain))),
                    AttributeData::Color(d) => AttributeData::Color(at(d, of(a.domain))),
                },
            })
            .collect(),
        materials: m.materials.clone(),
    }
}

/// `"Arm.L"` and `"Arm.R"` (also `_l`, `Left`...) belong together; other names mirror to themselves.
pub fn mirror_name(name: &str) -> String {
    for (a, b) in [(".L", ".R"), ("_L", "_R"), ("-L", "-R"), (".l", ".r"), ("_l", "_r"), ("-l", "-r"), ("Left", "Right"), ("left", "right"), ("LEFT", "RIGHT")] {
        for (from, to) in [(a, b), (b, a)] {
            if let Some(stem) = name.strip_suffix(from) {
                return format!("{stem}{to}");
            }
            if from.len() > 2 {
                if let Some(rest) = name.strip_prefix(from) {
                    return format!("{to}{rest}");
                }
            } else {
                // Blender also reads the side before a number: Arm.L.001
                if let Some((stem, n)) = name.rsplit_once('.') {
                    if n.bytes().all(|c| c.is_ascii_digit()) && !n.is_empty() {
                        if let Some(s) = stem.strip_suffix(from) {
                            return format!("{s}{to}.{n}");
                        }
                    }
                }
            }
        }
    }
    name.into()
}
/// Make the mesh the same on both sides of the plane `axis = 0` by copying one side over the other.
/// Left and right vertex groups swap names on the copy.
pub fn symmetrize(m: &Mesh, axis: usize, from_positive: bool, threshold: f32) -> Result<Edited> {
    let mut n = Vec3::ZERO;
    n[axis] = 1.0;
    let half = bisect(m, &vec![true; m.face_count()], Vec3::ZERO, n, if from_positive { Clear::Below } else { Clear::Above }, false)?.mesh;
    let mut half = delete_flat(&half, axis);
    let keep = if from_positive { 1.0 } else { -1.0 };
    // the seam sits exactly on the plane
    let mut p = half.positions.to_vec();
    let mut seam = vec![false; p.len()];
    for (v, p) in p.iter_mut().enumerate() {
        if p[axis] * keep <= threshold {
            p[axis] = 0.0;
            seam[v] = true;
        }
    }
    // shape keys of seam vertices must not leave the plane either
    for k in half.shape_keys.iter_mut().filter(|k| k.positions.len() == seam.len()) {
        let q = k.positions.make_mut();
        q.iter_mut().zip(&seam).filter(|(_, s)| **s).for_each(|(q, _)| q[axis] = 0.0);
    }
    set_positions(&mut half, p);
    let nv = half.vert_count();
    let nf = half.face_count();
    let mut flip_axis = Vec3::ONE;
    flip_axis[axis] = -1.0;
    let mut other = flip(&half, &(0..nf as u32).collect::<Vec<_>>());
    if !other.corner_normals.is_empty() {
        let n: Vec<Vec3> = other.corner_normals.iter().map(|n| -*n * flip_axis).collect();
        other.corner_normals = n.into();
    }
    other.positions = other.positions.iter().map(|p| *p * flip_axis).collect();
    other.shape_keys.iter_mut().for_each(|k| k.positions = k.positions.iter().map(|p| *p * flip_axis).collect());
    // Arm.L becomes Arm.R
    let groups = half.vertex_groups.clone();
    let mut names = groups.clone();
    let map: Vec<u32> = groups.iter().map(|g| { let o = mirror_name(g); names.iter().position(|n| *n == o).unwrap_or_else(|| { names.push(o); names.len() - 1 }) as u32 }).collect();
    other.deform.weights = other.deform.weights.iter().map(|w| VertWeight { group: map[w.group as usize], ..*w }).collect();
    (half.vertex_groups, other.vertex_groups) = (names.clone(), names);
    // shape keys come in pairs as well: the copy of Smile.L goes into Smile.R
    if other.shape_keys.len() > 1 {
        let names: Vec<String> = other.shape_keys.iter().map(|k| k.name.clone()).collect();
        let old = other.shape_keys.clone();
        for (i, n) in names.iter().enumerate() {
            if let Some(j) = names.iter().position(|x| *x == mirror_name(n)) {
                other.shape_keys[i].positions = old[j].positions.clone();
            }
        }
    }
    let both = concat(&half, &other);
    let target: Vec<u32> = (0..both.vert_count()).map(|v| if v >= nv && seam[v - nv] { v - nv } else { v } as u32).collect();
    let mut out = weld(&both, &target, &[]);
    out.verts.clear();
    out.faces = (nf as u32..out.mesh.face_count() as u32).collect();
    Ok(out)
}
/// Faces that lie in the mirror plane would become double walls.
fn delete_flat(m: &Mesh, axis: usize) -> Mesh {
    let eps = m.bounds().size().max_element() * 1e-6;
    let flat: Vec<u32> = (0..m.face_count() as u32).filter(|f| m.face_verts(*f as usize).iter().all(|v| m.positions[*v as usize][axis].abs() <= eps)).collect();
    if flat.is_empty() { m.clone() } else { delete(m, Delete::Faces, &flat).mesh }
}
