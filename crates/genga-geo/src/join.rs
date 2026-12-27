//! Put several meshes into one, with everything they carry.

use genga_core::*;

pub struct Part<'a> {
    pub mesh: &'a Mesh,
    /// into the space of the result; a mirroring transform turns the faces around
    pub transform: Affine3A,
    /// material per slot; `None` = the mesh's own
    pub materials: Option<Vec<Option<String>>>,
}

/// Materials, vertex groups, UV maps, colours, shape keys and attributes are matched by name; the
/// first part's active UV map and colour stay active. What a part lacks gets the default.
pub fn join(parts: &[Part]) -> Mesh {
    let mut out = Mesh::default();
    let (mut pos, mut edges, mut offs, mut cv, mut ce) = (vec![], vec![], vec![0u32], vec![], vec![]);
    let any = |f: fn(&Mesh) -> bool| parts.iter().any(|p| f(p.mesh));
    // (vertices, edges, faces, corners) before each part
    let mut base = vec![];
    let mut flips = vec![];
    for p in parts {
        let m = p.mesh;
        let (v0, e0, c0) = (pos.len() as u32, edges.len() as u32, cv.len() as u32);
        base.push((pos.len(), edges.len(), offs.len() - 1, cv.len()));
        flips.push(p.transform.matrix3.determinant() < 0.0);
        pos.extend(m.positions.iter().map(|q| p.transform.transform_point3(*q)));
        edges.extend(m.edges.iter().map(|e| e.map(|v| v + v0)));
        offs.extend(m.face_offsets.iter().skip(1).map(|o| o + c0));
        cv.extend(corners(m, &m.corner_verts, *flips.last().unwrap()).map(|v| v + v0));
        // edge i lies between corner i and i + 1, so turning a face around shifts them by one
        if *flips.last().unwrap() {
            for f in 0..m.face_count() {
                let r = m.face_range(f);
                let n = r.len();
                ce.extend((0..n).map(|j| m.corner_edges[r.start + (2 * n - 2 - j) % n] + e0));
            }
        } else {
            ce.extend(m.corner_edges.iter().map(|e| e + e0));
        }
    }
    let (nv, ne, nf, nc) = (pos.len(), edges.len(), offs.len() - 1, cv.len());
    (out.positions, out.edges, out.face_offsets, out.corner_verts, out.corner_edges) = (pos.into(), edges.into(), offs.into(), cv.into(), ce.into());

    // one value per element, defaults where a part has none; empty when nobody has any
    fn gather<T: Copy>(parts: &[Part], base: &[(usize, usize, usize, usize)], n: usize, at: fn(&(usize, usize, usize, usize)) -> usize, d: T, get: impl Fn(&Mesh) -> &Buf<T>) -> Buf<T> {
        if parts.iter().all(|p| get(p.mesh).is_empty()) {
            return Buf::new();
        }
        let mut v = vec![d; n];
        for (p, b) in parts.iter().zip(base) {
            let src = get(p.mesh);
            v[at(b)..at(b) + src.len()].copy_from_slice(src);
        }
        v.into()
    }
    out.face_smooth = gather(parts, &base, nf, |b| b.2, 0, |m| &m.face_smooth);
    out.face_select = gather(parts, &base, nf, |b| b.2, 0, |m| &m.face_select);
    out.vert_select = gather(parts, &base, nv, |b| b.0, 0, |m| &m.vert_select);
    out.edge_select = gather(parts, &base, ne, |b| b.1, 0, |m| &m.edge_select);
    out.edge_sharp = gather(parts, &base, ne, |b| b.1, 0, |m| &m.edge_sharp);
    out.edge_seam = gather(parts, &base, ne, |b| b.1, 0, |m| &m.edge_seam);
    out.edge_crease = gather(parts, &base, ne, |b| b.1, 0.0, |m| &m.edge_crease);
    out.edge_bevel_weight = gather(parts, &base, ne, |b| b.1, 0.0, |m| &m.edge_bevel_weight);

    // materials by name
    let mut fm = vec![0u32; nf];
    for (p, b) in parts.iter().zip(&base) {
        let slots = p.materials.as_ref().unwrap_or(&p.mesh.materials);
        let map: Vec<u32> = slots
            .iter()
            .map(|s| match out.materials.iter().position(|m| m == s) {
                Some(i) => i as u32,
                None => {
                    out.materials.push(s.clone());
                    out.materials.len() as u32 - 1
                }
            })
            .collect();
        for f in 0..p.mesh.face_count() {
            fm[b.2 + f] = map.get(p.mesh.material_of(f) as usize).copied().unwrap_or(0);
        }
    }
    if fm.iter().any(|m| *m != 0) {
        out.face_material = fm.into();
    }

    // custom normals only survive when every part has them
    if any(|m| !m.corner_normals.is_empty()) && parts.iter().all(|p| p.mesh.face_count() == 0 || !p.mesh.corner_normals.is_empty()) {
        out.corner_normals = parts
            .iter()
            .zip(&flips)
            .flat_map(|(p, f)| {
                let it = p.transform.matrix3.inverse().transpose();
                let sign = if *f { -1.0 } else { 1.0 };
                corners(p.mesh, &p.mesh.corner_normals, *f).map(move |n| Vec3::from(it * Vec3A::from(n)).normalize_or_zero() * sign).collect::<Vec<_>>()
            })
            .collect();
    }

    // UV maps and colours: by name, but a part's active one joins the first part's active one
    let main_uv = parts.iter().find_map(|p| p.mesh.uv_maps.get(p.mesh.active_uv)).map(|u| u.name.clone());
    let uv_name = |m: &Mesh, i: usize| if i == m.active_uv { main_uv.clone().unwrap() } else { m.uv_maps[i].name.clone() };
    for (k, p) in parts.iter().enumerate() {
        for i in 0..p.mesh.uv_maps.len() {
            let name = uv_name(p.mesh, i);
            let at = out.uv_maps.iter().position(|u| u.name == name).unwrap_or_else(|| {
                out.uv_maps.push(UvMap { name, data: vec![Vec2::ZERO; nc].into() });
                out.uv_maps.len() - 1
            });
            let d = out.uv_maps[at].data.make_mut();
            for (j, uv) in corners(p.mesh, &p.mesh.uv_maps[i].data, flips[k]).enumerate() {
                d[base[k].3 + j] = uv;
            }
        }
    }
    out.active_uv = main_uv.and_then(|n| out.uv_maps.iter().position(|u| u.name == n)).unwrap_or(0);
    let main_col = parts.iter().find_map(|p| p.mesh.colors.get(p.mesh.active_color)).map(|c| c.name.clone());
    for (k, p) in parts.iter().enumerate() {
        for (i, c) in p.mesh.colors.iter().enumerate() {
            let name = if i == p.mesh.active_color { main_col.clone().unwrap() } else { c.name.clone() };
            let at = out.colors.iter().position(|u| u.name == name).unwrap_or_else(|| {
                out.colors.push(ColorAttribute { name, domain: Domain::Corner, data: vec![[1.0; 4]; nc].into() });
                out.colors.len() - 1
            });
            let d = out.colors[at].data.make_mut();
            if c.domain == Domain::Corner {
                corners(p.mesh, &c.data, flips[k]).enumerate().for_each(|(j, x)| d[base[k].3 + j] = x);
            } else {
                corners(p.mesh, &p.mesh.corner_verts, flips[k]).enumerate().for_each(|(j, v)| d[base[k].3 + j] = c.data[v as usize]);
            }
        }
    }
    out.active_color = main_col.and_then(|n| out.colors.iter().position(|u| u.name == n)).unwrap_or(0);

    // vertex groups by name
    if any(|m| !m.vertex_groups.is_empty()) {
        let mut rows = vec![vec![]; nv];
        for (p, b) in parts.iter().zip(&base) {
            let map: Vec<u32> = p
                .mesh
                .vertex_groups
                .iter()
                .map(|g| out.vertex_groups.iter().position(|x| x == g).unwrap_or_else(|| { out.vertex_groups.push(g.clone()); out.vertex_groups.len() - 1 }) as u32)
                .collect();
            if !p.mesh.deform.is_empty() {
                for v in 0..p.mesh.vert_count() {
                    rows[b.0 + v] = p.mesh.deform.of(v).iter().map(|w| VertWeight { group: map[w.group as usize], weight: w.weight }).collect();
                }
            }
        }
        out.deform = Deform::from_rows(&rows);
    }

    // shape keys by name; parts without one stay in their base shape
    for (p, b) in parts.iter().zip(&base) {
        for key in &p.mesh.shape_keys {
            let at = out.shape_keys.iter().position(|k| k.name == key.name).unwrap_or_else(|| {
                out.shape_keys.push(ShapeKey { name: key.name.clone(), positions: out.positions.clone() });
                out.shape_keys.len() - 1
            });
            let d = out.shape_keys[at].positions.make_mut();
            for (i, q) in key.positions.iter().enumerate() {
                d[b.0 + i] = p.transform.transform_point3(*q);
            }
        }
    }

    // free attributes: same name, domain and type
    for (k, p) in parts.iter().enumerate() {
        for a in &p.mesh.attributes {
            let n = match a.domain { Domain::Point => nv, Domain::Edge => ne, Domain::Face => nf, Domain::Corner => nc };
            let at = match a.domain { Domain::Point => base[k].0, Domain::Edge => base[k].1, Domain::Face => base[k].2, Domain::Corner => base[k].3 };
            let i = out.attributes.iter().position(|x| x.name == a.name && x.domain == a.domain && std::mem::discriminant(&x.data) == std::mem::discriminant(&a.data)).unwrap_or_else(|| {
                out.attributes.push(Attribute { name: a.name.clone(), domain: a.domain, data: a.data.filled(n) });
                out.attributes.len() - 1
            });
            let order: Option<Vec<usize>> = (a.domain == Domain::Corner && flips[k]).then(|| flipped(p.mesh).collect());
            out.attributes[i].data.write(at, &a.data, order.as_deref());
        }
    }
    out
}

/// Corner values in face order, or with every face turned around.
fn corners<'a, T: Copy>(m: &'a Mesh, v: &'a [T], flip: bool) -> Box<dyn Iterator<Item = T> + 'a> {
    if flip { Box::new(flipped(m).map(|i| v[i])) } else { Box::new(v.iter().copied()) }
}
fn flipped(m: &Mesh) -> impl Iterator<Item = usize> + '_ {
    (0..m.face_count()).flat_map(|f| m.face_range(f).rev())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn volume(m: &Mesh) -> f32 {
        let (t, _) = m.triangulate();
        t.iter().map(|t| { let [a, b, c] = t.map(|c| m.positions[m.corner_verts[c as usize] as usize]); a.dot(b.cross(c)) / 6.0 }).sum()
    }
    #[test]
    fn joins_and_mirrors() {
        let mut a = Primitive::from_name("cube").unwrap().build();
        a.materials = vec![Some("Red".into())];
        a.vertex_groups = vec!["A".into()];
        a.deform = Deform::from_rows(&vec![vec![VertWeight { group: 0, weight: 0.5 }]; 8]);
        let mut b = Primitive::from_name("cone").unwrap().build();
        b.materials = vec![Some("Blue".into()), Some("Red".into())];
        b.face_material = vec![1; b.face_count()].into();
        b.uv_maps[0].name = "Other".into();
        b.vertex_groups = vec!["B".into(), "A".into()];
        b.deform = Deform::from_rows(&vec![vec![VertWeight { group: 1, weight: 1.0 }]; b.vert_count()]);
        b.shape_keys.push(ShapeKey { name: "Tall".into(), positions: b.positions.iter().map(|p| *p * 2.0).collect() });
        let flip = Affine3A::from_scale_rotation_translation(vec3(-1.0, 1.0, 1.0), Quat::IDENTITY, vec3(5.0, 0.0, 0.0));
        let j = join(&[Part { mesh: &a, transform: Affine3A::IDENTITY, materials: None }, Part { mesh: &b, transform: flip, materials: None }]);
        j.validate().unwrap();
        assert!((volume(&j) - volume(&a) - volume(&b)).abs() < 1e-3, "mirrored parts still face outwards");
        assert_eq!(j.materials, [Some("Red".into()), Some("Blue".into())]);
        assert_eq!(j.material_of(8), 0);
        assert_eq!(j.uv_maps.len(), 1);
        assert_eq!((j.deform.weight(3, 0), j.deform.weight(10, 0), j.vertex_groups.len()), (0.5, 1.0, 2));
        let k = &j.shape_keys[0].positions;
        assert_eq!(k[0], j.positions[0]);
        assert_ne!(k[10], j.positions[10]);
    }
}
