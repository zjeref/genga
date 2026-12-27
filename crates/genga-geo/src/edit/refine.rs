//! Triangles of a wanted size in a part of the surface ("dynamic topology").

use super::{subdivide::Cuts, *};

/// More faces than this are a mistake in the numbers, not a wish.
const MOST: usize = 4_000_000;

/// Give the surface triangles with sides of about `size` wherever `near` says so: longer edges are
/// split, longest first, so that no slivers appear; shorter ones between triangles are joined. Faces
/// that already fit stay as they are, quads too. Lengths are measured on shape key `key`.
/// `near` gets the mesh as it is at that moment, its points and a face.
pub fn refine(m: &Mesh, key: Option<usize>, size: f32, near: impl Fn(&Mesh, &[Vec3], u32) -> bool + Sync) -> Result<Mesh> {
    if !(size > 0.0 && size.is_finite()) {
        return Err(Error::invalid("the detail size must be more than 0"));
    }
    let mut m = Mesh { primitive: None, ..m.clone() };
    while let Some(n) = longer(&m, key, size * 4.0 / 3.0, &near)? {
        m = n;
    }
    // a round joins about every eighth vertex to a neighbour
    for _ in 0..40 {
        let Some(n) = shorter(&m, key, size * 0.4, &near) else { break };
        m = n;
    }
    Ok(m)
}
fn close(m: &Mesh, p: &[Vec3], near: &(impl Fn(&Mesh, &[Vec3], u32) -> bool + Sync)) -> Vec<u32> {
    (0..m.face_count() as u32).into_par_iter().with_min_len(1 << 10).filter(|f| near(m, p, *f)).collect()
}
/// One round of splitting, or nothing when all is fine enough.
fn longer(m: &Mesh, key: Option<usize>, most: f32, near: &(impl Fn(&Mesh, &[Vec3], u32) -> bool + Sync)) -> Result<Option<Mesh>> {
    let t = Topo::new(m);
    let p = shape(m, key);
    let len = |e: u32| { let [a, b] = m.edges[e as usize]; p[a as usize].distance(p[b as usize]) };
    let sides = |f: u32| m.corner_edges[m.face_range(f as usize)].iter().copied();
    let longest = |f: u32| sides(f).max_by(|a, b| len(*a).total_cmp(&len(*b)).then(b.cmp(a))).unwrap();
    let mut want = vec![false; m.edge_count()];
    let mut todo = vec![];
    for f in close(m, &p, near) {
        for e in sides(f).filter(|e| len(*e) > most) {
            if !std::mem::replace(&mut want[e as usize], true) {
                todo.push(e);
            }
        }
    }
    if todo.is_empty() {
        return Ok(None);
    }
    // before a side its triangle's longest one has to go, on both sides of it and so on
    let (mut polygons, mut splits) = (vec![], vec![]);
    let mut seen = vec![false; m.face_count()];
    while let Some(e) = todo.pop() {
        let mut first = true;
        for f in t.edge_faces(e) {
            let l = longest(f);
            first &= l == e;
            if m.face_range(f as usize).len() > 3 && !std::mem::replace(&mut seen[f as usize], true) {
                polygons.push(f);
            }
            if !std::mem::replace(&mut want[l as usize], true) {
                todo.push(l);
            }
        }
        if first {
            splits.push(e);
        }
    }
    if !polygons.is_empty() {
        return Ok(Some(triangulate(m, &polygons, QuadCut::Shortest).mesh));
    }
    if m.face_count() + splits.len() * 2 > MOST {
        return Err(Error::invalid(format!("this detail would make more than {} million faces; use a bigger one", MOST / 1_000_000)));
    }
    let mut b = Build::new(m);
    let mut cuts = Cuts::new(m, 1);
    splits.sort_unstable();
    for e in &splits {
        cuts.add(&mut b, *e, std::iter::once(0.5), |_, p| p);
    }
    for e in &splits {
        for c in &t.edge_corners()[*e as usize] {
            // the corner before the new one, the new one, and the two others
            let f = t.face_of(*c);
            let ring = cuts.ring(&mut b, &t, f);
            let k = (*c as usize - m.face_range(f as usize).start) + 1;
            let at = |i: usize| ring[(k + i) % 4];
            b.kill_face(f);
            b.face(f, [at(0), at(1), at(2)]);
            b.face(f, [at(3), at(0), at(2)]);
        }
    }
    Ok(Some(b.finish().mesh))
}
/// One round of joining, or nothing when no edge is too short.
fn shorter(m: &Mesh, key: Option<usize>, least: f32, near: &(impl Fn(&Mesh, &[Vec3], u32) -> bool + Sync)) -> Option<Mesh> {
    let t = &Topo::new(m);
    let p = shape(m, key);
    let at = |v: u32| p[v as usize];
    let marked = |e: u32| [&m.edge_seam, &m.edge_sharp].iter().any(|b| b.get(e as usize).is_some_and(|x| *x != 0));
    let mut list: Vec<(f32, u32)> = vec![];
    let mut seen = vec![false; m.edge_count()];
    for f in close(m, &p, near) {
        for e in &m.corner_edges[m.face_range(f as usize)] {
            let l = { let [a, b] = m.edges[*e as usize]; at(a).distance(at(b)) };
            if l < least && !std::mem::replace(&mut seen[*e as usize], true) {
                list.push((l, *e));
            }
        }
    }
    list.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut busy = vec![false; m.vert_count()];
    let mut chosen = vec![];
    for (_, e) in list {
        let [a, b] = m.edges[e as usize];
        let around = |v: u32| t.vert_edges()[v as usize].iter().map(move |e| (*e, t.across(*e, v)));
        // only inside a closed fan of plain edges, and not twice in one place
        if t.edge_faces(e).any(|f| m.face_range(f as usize).len() != 3) || around(a).chain(around(b)).any(|(e, v)| busy[v as usize] || marked(e) || t.edge_corners()[e as usize].len() != 2) {
            continue;
        }
        // two neighbours in common, or the surface would touch itself
        if around(a).filter(|x| around(b).any(|y| x.1 == y.1)).count() != 2 {
            continue;
        }
        let mid = (at(a) + at(b)) * 0.5;
        let turned = [a, b].iter().flat_map(|v| t.vert_corners()[*v as usize].iter()).any(|c| {
            let v = m.face_verts(t.face_of(*c) as usize);
            if v.contains(&a) && v.contains(&b) {
                return false;
            }
            let was: Vec<Vec3> = v.iter().map(|v| at(*v)).collect();
            let now: Vec<Vec3> = v.iter().map(|v| if *v == a || *v == b { mid } else { at(*v) }).collect();
            let (x, y) = (loop_normal(&was), loop_normal(&now));
            x.dot(y) < 0.5 * x.length() * y.length() || y.length_squared() <= 1e-4 * x.length_squared()
        });
        if turned {
            continue;
        }
        around(a).chain(around(b)).for_each(|(_, v)| busy[v as usize] = true);
        chosen.push(e);
    }
    (!chosen.is_empty()).then(|| collapse(m, &chosen).mesh)
}
