//! One skin around body, armour and things that only touch each other: taken apart so that each can move alone.

use super::cut::split;
use super::subdivide::Cuts;
use super::*;
use crate::bvh::MeshBvh;

/// A closed surface with parts lifted off it.
pub struct Lifted {
    pub mesh: Mesh,
    /// the faces of each part, with its rim
    pub parts: Vec<Vec<u32>>,
    /// the faces of the surface that now go on below the parts
    pub below: Vec<u32>,
    /// what each old face and vertex is now, `NONE` = gone
    pub faces: Vec<u32>,
    pub verts: Vec<u32>,
}

/// Make each part (a set of faces) a shell of its own with a thin rim, and let the surface go on below it,
/// smooth and `depth` farther in. Nothing changes to the eye until something moves. Where `open` says so for a face
/// the surface does not go on, and faces beside the parts for which it says so go as well: something else fills the
/// limb there.
pub fn lift(m: &Mesh, parts: &[Vec<u32>], depth: f32, open: &dyn Fn(u32) -> bool) -> Lifted {
    let t = Topo::new(m);
    let mut owner = vec![NONE; m.face_count()];
    parts.iter().enumerate().for_each(|(i, p)| p.iter().for_each(|f| owner[*f as usize] = i as u32));
    let below = indices(&owner.iter().map(|o| *o != NONE).collect::<Vec<_>>());
    let gone: Vec<u32> = (0..m.face_count() as u32).filter(|f| open(*f)).collect();
    let mut inner = vec![false; m.vert_count()];
    below.iter().for_each(|f| m.face_verts(*f as usize).iter().for_each(|v| inner[*v as usize] = true));
    let mut rim = vec![false; m.vert_count()];
    (0..m.face_count()).filter(|f| owner[*f] == NONE).for_each(|f| m.face_verts(f).iter().for_each(|v| if inner[*v as usize] { rim[*v as usize] = true }));

    // the skin below: no spikes and folds, and nowhere outside of the part
    let shell = extract(m, &below, &[], &[]);
    let bvh = MeshBvh::new(&shell);
    let normal = m.vert_normals();
    let weight: Vec<f32> = inner.iter().zip(&rim).map(|(i, r)| (*i && !*r) as u32 as f32).collect();
    let mut p = smooth_positions(m, &m.positions, &weight, 0.5, 24, false, true);
    for v in 0..p.len() {
        if rim[v] {
            p[v] -= normal[v] * depth * 0.12;
        } else if weight[v] > 0.0 {
            let Some(h) = bvh.nearest(p[v], f32::INFINITY) else { continue };
            let thick = bvh.ray(h.position - h.normal * depth * 0.01, -h.normal, depth * 6.0).map_or(depth * 6.0, |x| x.distance);
            let want = depth.min(thick * 0.4);
            if (p[v] - h.position).dot(h.normal) > -want {
                p[v] = h.position - h.normal * want;
            }
        }
    }

    let mut b = Build::new(m);
    p.iter().enumerate().filter(|(v, _)| inner[*v]).for_each(|(v, q)| b.set_position(v as u32, *q));
    let mut made: Vec<Vec<u32>> = vec![];
    for (i, part) in parts.iter().enumerate() {
        let mut n: std::collections::HashMap<u32, Vec3> = Default::default();
        part.iter().for_each(|f| { let k = m.face_normal_raw(*f as usize); m.face_verts(*f as usize).iter().for_each(|v| *n.entry(*v).or_default() += k) });
        let mut ids: std::collections::HashMap<u32, u32> = Default::default();
        let mut lips: std::collections::HashMap<u32, u32> = Default::default();
        let mut faces = vec![];
        for f in part {
            b.fresh = false;
            let c: Vec<(u32, Src)> = m.face_range(*f as usize).map(|c| { let v = m.corner_verts[c]; (*ids.entry(v).or_insert_with(|| b.vert(m.positions[v as usize], Src::copy(v))), Src::copy(c as u32)) }).collect();
            for (k, c0) in m.face_range(*f as usize).enumerate() {
                b.style(c[k].0, c[(k + 1) % c.len()].0, m.corner_edges[c0]);
            }
            faces.push(b.face(*f, c));
        }
        b.fresh = true;
        for f in part {
            for c in m.face_range(*f as usize) {
                let e = m.corner_edges[c];
                if t.edge_faces(e).any(|o| o != *f && owner[o as usize] == i as u32) { continue; }
                let d = t.next(c as u32);
                let (x, y) = (m.corner_verts[c], m.corner_verts[d as usize]);
                let mut lip = |v: u32| *lips.entry(v).or_insert_with(|| b.vert(m.positions[v as usize] - n[&v].normalize_or_zero() * depth * 0.8, Src::copy(v)));
                let (lx, ly) = (lip(x), lip(y));
                faces.push(b.face(*f, [(ids[&y], Src::copy(d)), (ids[&x], Src::copy(c as u32)), (lx, Src::copy(c as u32)), (ly, Src::copy(d))]));
            }
        }
        made.push(faces);
    }
    gone.iter().for_each(|f| b.kill_face(*f));
    let r = b.finish();
    let mut mesh = r.mesh;
    let below: Vec<u32> = below.iter().map(|f| r.faces[*f as usize]).filter(|f| *f != NONE).collect();
    if !mesh.corner_normals.is_empty() {
        // custom normals below the parts belong to the shape that was there
        let n = extract(&mesh, &below, &[], &[]).vert_normals();
        let mut k: std::collections::HashMap<u32, usize> = Default::default();
        let mut used: Vec<u32> = below.iter().flat_map(|f| mesh.face_verts(*f as usize).to_vec()).collect();
        used.sort_unstable();
        used.dedup();
        used.iter().enumerate().for_each(|(i, v)| { k.insert(*v, i); });
        let mut all = mesh.corner_normals.to_vec();
        below.iter().flat_map(|f| mesh.face_range(*f as usize)).for_each(|c| all[c] = n[k[&mesh.corner_verts[c]]]);
        mesh.corner_normals = all.into();
    }
    Lifted { parts: made.into_iter().map(|p| p.into_iter().filter(|f| *f != NONE).map(|f| r.faces[f as usize]).filter(|f| *f != NONE).collect()).collect(), below, faces: r.faces[..m.face_count()].to_vec(), verts: r.verts[..m.vert_count()].to_vec(), mesh }
}

/// Put a new vertex on each edge that has a share (0..1 from its first vertex on; NAN = none) and cut the triangles
/// between them, so that a line drawn across the surface becomes edges.
pub fn split_at(m: &Mesh, share: &[f32]) -> Mesh {
    let t = Topo::new(m);
    let mut b = Build::new(m);
    let mut cuts = Cuts::new(m, 1);
    for (e, k) in share.iter().enumerate() {
        if *k > 0.0 && *k < 1.0 { cuts.add(&mut b, e as u32, std::iter::once(*k), |_, p| p); }
    }
    for f in 0..m.face_count() as u32 {
        let r = m.face_range(f as usize);
        if !m.corner_edges[r.clone()].iter().any(|e| cuts.first[*e as usize] != NONE) { continue; }
        let ring = cuts.ring(&mut b, &t, f);
        let on: Vec<u32> = m.corner_edges[r.clone()].iter().map(|e| cuts.first[*e as usize]).filter(|v| *v != NONE).collect();
        let mut polys = vec![ring];
        match on[..] {
            // to the corner on the other side
            [v] if r.len() == 3 => {
                let c = r.clone().find(|c| { let e = m.corner_edges[*c]; cuts.first[e as usize] == v }).unwrap();
                let far = r.clone().map(|c| m.corner_verts[c]).find(|x| !m.edges[m.corner_edges[c] as usize].contains(x));
                if let Some(x) = far { split(&mut polys, v, x); }
            }
            _ => for i in 0..on.len() { if on.len() > 2 || i == 0 { split(&mut polys, on[i], on[(i + 1) % on.len()]); } },
        }
        b.kill_face(f);
        polys.into_iter().for_each(|p| { b.face(f, p); });
    }
    b.finish().mesh
}
/// Add faces that all look like one face of `m`. Corners from `m.vert_count()` on are the points of `new`. The new
/// faces and vertices are the last ones.
pub fn add_faces(m: &Mesh, new: &[Vec3], faces: &[Vec<u32>], like: u32) -> Mesh {
    let mut b = Build::new(m);
    let look = m.face_range(like as usize);
    let v = m.corner_verts[look.start];
    let ids: Vec<u32> = new.iter().map(|p| b.vert(*p, Src::copy(v))).collect();
    let n = m.vert_count();
    for f in faces {
        b.face(like, f.iter().enumerate().map(|(i, x)| (if (*x as usize) < n { *x } else { ids[*x as usize - n] }, Src::copy((look.start + i % look.len()) as u32))).collect::<Vec<_>>());
    }
    let mut out = b.finish().mesh;
    let first = out.face_count() - faces.len();
    let list: Vec<(u32, u32)> = (first as u32..out.face_count() as u32).map(|f| (f, like)).collect();
    paint_like(&mut out, &list);
    if !out.corner_normals.is_empty() {
        let n = out.vert_normals();
        let mut all = out.corner_normals.to_vec();
        (out.face_range(first).start..out.corner_count()).for_each(|c| all[c] = n[out.corner_verts[c] as usize]);
        out.corner_normals = all.into();
    }
    out
}

/// Cut a surface along edges and close both sides. The new faces look like the faces next to them.
pub fn cut_apart(m: &Mesh, edges: &[u32]) -> Edited {
    let key = |m: &Mesh, e: u32| { let [a, b] = m.edges[e as usize].map(|v| m.positions[v as usize].to_array().map(f32::to_bits)); if a < b { (a, b) } else { (b, a) } };
    let old: std::collections::HashSet<_> = { let t = Topo::new(m); (0..m.edge_count() as u32).filter(|e| t.edge_valence(*e) == 1).map(|e| key(m, e)).collect() };
    let mut open = split_edges(m, edges).mesh;
    // an arm that still hangs on at the shoulder comes free along a slit: the border runs down one side and back up the
    // other. Each side gets a lid of its own; one lid over both would tie them together again
    let mut shut = std::collections::HashSet::new();
    let mut lids: Vec<(Vec<u32>, u32)> = vec![];
    {
        let t = Topo::new(&open);
        let at = |v: u32| open.positions[v as usize].to_array().map(f32::to_bits);
        for l in boundary_loops(&t) {
            let n = l.len();
            let Some(rim) = (0..n).map(|i| t.find_edge(l[i], l[(i + 1) % n]).filter(|e| !old.contains(&key(&open, *e)))).collect::<Option<Vec<u32>>>() else { continue };
            let ends: Vec<usize> = (0..n).filter(|i| at(l[(i + n - 1) % n]) == at(l[(i + 1) % n])).collect();
            if ends.is_empty() { continue; }
            shut.extend(rim.iter().map(|e| key(&open, *e)));
            for (k, a) in ends.iter().enumerate() {
                let long = (ends[(k + 1) % ends.len()] + n - a) % n;
                if long < 2 { continue; }
                let mut line: Vec<u32> = (0..=long).map(|i| l[(a + i) % n]).collect();
                let Some(f) = t.edge_faces(rim[*a]).next() else { continue };
                // the lid runs against the face beside it
                if open.face_range(f as usize).any(|c| open.corner_edges[c] == rim[*a] && open.corner_verts[c] == line[0]) { line.reverse(); }
                lids.push((line, f));
            }
        }
    }
    for (line, like) in lids {
        let free = Topo::new(&open).find_edge(line[0], line[line.len() - 1]).is_none();
        let c = open.vert_count() as u32;
        if line.len() == 3 {
            if free { open = add_faces(&open, &[], &[line], like); }
            continue;
        }
        let middle = line.iter().map(|v| open.positions[*v as usize]).sum::<Vec3>() / line.len() as f32;
        let mut fan: Vec<Vec<u32>> = line.windows(2).map(|w| vec![w[0], w[1], c]).collect();
        if free { fan.push(vec![line[line.len() - 1], line[0], c]); }
        open = add_faces(&open, &[middle], &fan, like);
    }
    let new: Vec<bool> = { let t = Topo::new(&open); (0..open.edge_count() as u32).map(|e| t.edge_valence(e) == 1 && !old.contains(&key(&open, e)) && !shut.contains(&key(&open, e))).collect() };
    let (mut r, _) = fill_holes(&open, Some(&new), 0);
    let caps = mask(r.mesh.face_count(), &r.faces);
    let beside: Vec<Option<u32>> = {
        let t = Topo::new(&r.mesh);
        let near = |f: u32| r.mesh.face_range(f as usize).find_map(|c| t.edge_faces(r.mesh.corner_edges[c]).find(|o| !caps[*o as usize]));
        let mut l: Vec<Option<u32>> = r.faces.iter().map(|f| near(*f)).collect();
        // faces in the middle of a cap look like the one before them
        for i in 0..l.len() { if l[i].is_none() && i > 0 { l[i] = l[i - 1] } }
        l
    };
    let list: Vec<(u32, u32)> = r.faces.iter().zip(beside).filter_map(|(f, o)| Some((*f, o?))).collect();
    paint_like(&mut r.mesh, &list);
    r
}
/// Give faces the colour of the middle of other faces: (face, looks like).
pub fn paint_like(m: &mut Mesh, list: &[(u32, u32)]) {
    let size = m.bounds().size().max_element().max(1e-9);
    for k in 0..m.uv_maps.len() {
        if m.uv_maps[k].data.len() != m.corner_count() { continue; }
        let mut data = m.uv_maps[k].data.to_vec();
        for (f, like) in list {
            let r = m.face_range(*like as usize);
            let at = r.clone().map(|c| m.uv_maps[k].data[c]).sum::<Vec2>() / r.len() as f32;
            for c in m.face_range(*f as usize) {
                let p = m.positions[m.corner_verts[c] as usize] / size;
                // tiny, but not a point: a point has no direction for a normal map
                data[c] = at + (p.truncate() + vec2(p.z, p.z * 0.7)) * 2e-4;
            }
        }
        m.uv_maps[k].data = data.into();
    }
    if !m.face_material.is_empty() {
        let mut slot = m.face_material.to_vec();
        list.iter().for_each(|(f, like)| slot[*f as usize] = slot[*like as usize]);
        m.face_material = slot.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tube() -> Mesh {
        Primitive::from_name("cylinder").unwrap().build()
    }
    #[test]
    fn a_part_is_lifted_and_the_skin_goes_on() {
        let ball = Primitive::from_name("sphere").unwrap().build();
        let top: Vec<u32> = (0..ball.face_count() as u32).filter(|f| ball.face_center(*f as usize).z > 0.5).collect();
        let l = lift(&ball, &[top.clone()], 0.05, &|_| false);
        l.mesh.validate().unwrap();
        assert_eq!(l.below.len(), top.len());
        assert!(l.parts[0].len() > top.len());
        // the ball is still closed, the cap is open below
        let t = Topo::new(&l.mesh);
        let open = |f: &u32| l.mesh.face_range(*f as usize).any(|c| t.edge_valence(l.mesh.corner_edges[c]) == 1);
        assert!(!l.below.iter().any(open));
        // the cap has its old place, the skin is deeper
        let high = |f: &[u32]| f.iter().flat_map(|f| l.mesh.face_verts(*f as usize)).map(|v| l.mesh.positions[*v as usize].z).fold(f32::MIN, f32::max);
        assert!((high(&l.parts[0]) - 1.0).abs() < 1e-5);
        assert!((0.5..0.96).contains(&high(&l.below)), "{}", high(&l.below));
    }
    #[test]
    fn a_line_across_becomes_edges_and_faces_can_be_added() {
        let m = Primitive::from_name("ico_sphere").unwrap().build();
        // where z = 0.2
        let share: Vec<f32> = m.edges.iter().map(|e| { let [a, b] = e.map(|v| m.positions[v as usize].z - 0.2); if a * b < 0.0 { a / (a - b) } else { f32::NAN } }).collect();
        let r = split_at(&m, &share);
        r.validate().unwrap();
        let t = Topo::new(&r);
        assert!((0..r.edge_count() as u32).all(|e| t.edge_valence(e) == 2));
        let sides = |f: usize| r.face_verts(f).iter().map(|v| r.positions[*v as usize].z - 0.2).fold((0.0f32, 0.0f32), |a, z| (a.0.min(z), a.1.max(z)));
        assert!((0..r.face_count()).all(|f| { let (lo, hi) = sides(f); lo > -1e-5 || hi < 1e-5 }));
        let f = r.face_verts(3).to_vec();
        let top = r.vert_count() as u32;
        let more = add_faces(&r, &[r.face_center(3) * 1.5], &[vec![f[1], f[0], top]], 3);
        more.validate().unwrap();
        assert_eq!((more.face_count(), more.vert_count(), more.edge_count()), (r.face_count() + 1, r.vert_count() + 1, r.edge_count() + 2));
    }
    #[test]
    fn a_cut_leaves_two_closed_pieces() {
        let m = subdivide_all(&tube());
        let t = Topo::new(&m);
        let up = |f: u32| m.face_center(f as usize).z > 0.0;
        let edges: Vec<u32> = (0..m.edge_count() as u32).filter(|e| { let f: Vec<u32> = t.edge_faces(*e).collect(); f.len() == 2 && up(f[0]) != up(f[1]) }).collect();
        assert!(edges.len() > 8);
        let r = cut_apart(&m, &edges).mesh;
        r.validate().unwrap();
        let t = Topo::new(&r);
        assert!((0..r.edge_count() as u32).all(|e| t.edge_valence(e) == 2));
        assert_eq!(crate::topo::vert_islands(&r).1, 2);
        // cut only half way around: still one piece, but no face leads from one side of the slit to the other
        let half: Vec<u32> = edges.iter().copied().filter(|e| m.edges[*e as usize].iter().map(|v| m.positions[*v as usize].y).sum::<f32>() > 0.1).collect();
        assert!((4..edges.len()).contains(&half.len()));
        let r = cut_apart(&m, &half).mesh;
        r.validate().unwrap();
        assert_eq!(crate::topo::vert_islands(&r).1, 1);
        assert!(r.face_count() > m.face_count());
        let t = Topo::new(&r);
        assert!((0..r.edge_count() as u32).all(|e| t.edge_valence(e) == 2));
        let mut side = vec![(false, false); r.vert_count()];
        for f in (0..r.face_count()).filter(|f| r.face_center(*f).z.abs() > 1e-4) {
            for v in r.face_verts(f) { if r.face_center(f).z > 0.0 { side[*v as usize].0 = true } else { side[*v as usize].1 = true } }
        }
        for f in 0..r.face_count() {
            let of: Vec<_> = r.face_verts(f).iter().map(|v| side[*v as usize]).collect();
            assert!(!(of.contains(&(true, false)) && of.contains(&(false, true))), "face {f} leads across");
        }
    }
    fn subdivide_all(m: &Mesh) -> Mesh {
        let all = vec![true; m.face_count()];
        bisect(m, &all, Vec3::ZERO, Vec3::Z, Clear::Nothing, false).unwrap().mesh
    }
}
