//! Ripping: the surface opens along edges and one side can be moved away.

use super::*;

/// Tear the mesh open at the chosen edges, or single vertices, and select the side that lies towards
/// `towards`; the caller moves it. Every chosen vertex gets a double: a line that ends inside the
/// surface tears on to the next vertex, and a single vertex along the two edges most across `towards`.
pub fn rip(m: &Mesh, edges: &[u32], verts: &[u32], towards: Vec3) -> Result<Edited> {
    let t = &Topo::new(m);
    let towards = towards.normalize_or_zero();
    let p = |v: u32| m.positions[v as usize];
    let dir = |e: u32, v: u32| (p(t.across(e, v)) - p(v)).normalize_or_zero();
    let chosen = indices(&mask(m.edge_count(), edges));
    let mut degree = vec![0u32; m.vert_count()];
    for e in &chosen {
        let n = t.edge_valence(*e);
        if n != 2 {
            return Err(Error::invalid(format!("edge {e} cannot be ripped: it has {n} faces; choose edges between two faces")));
        }
        m.edges[*e as usize].iter().for_each(|v| degree[*v as usize] += 1);
    }
    if let Some(v) = degree.iter().position(|d| *d > 2) {
        return Err(Error::invalid(format!("{} selected edges meet at vertex {v}, so it has no two sides; select single lines, for example {{\"loop\": edge}}", degree[v])));
    }
    let on_rim = |v: u32| t.vert_edges()[v as usize].iter().any(|e| t.edge_valence(*e) != 2);
    // the edge that goes on where `e` ends at `v`: rather one without a face in common
    let onward = |e: u32, v: u32| {
        let beside = |x: u32| t.edge_faces(x).any(|f| t.edge_faces(e).any(|g| f == g));
        t.vert_edges()[v as usize].iter().copied().filter(|x| *x != e).min_by(|a, b| beside(*a).cmp(&beside(*b)).then(dir(*a, v).dot(dir(e, v)).total_cmp(&dir(*b, v).dot(dir(e, v)))))
    };
    let lines = chains(m, &chosen);
    let mut cut = chosen;
    for c in lines.iter().filter(|c| !c.closed) {
        for (v, e) in [(c.verts[0], c.edges[0]), (*c.verts.last().unwrap(), *c.edges.last().unwrap())] {
            if !on_rim(v) {
                cut.extend(onward(e, v));
            }
        }
    }
    let single = if edges.is_empty() { indices(&mask(m.vert_count(), verts)) } else { vec![] };
    for v in &single {
        let across = t.vert_edges()[*v as usize].iter().copied().filter(|e| t.edge_valence(*e) == 2).min_by(|a, b| dir(*a, *v).dot(towards).abs().total_cmp(&dir(*b, *v).dot(towards).abs()));
        let Some(e) = across else { return Err(Error::invalid(format!("vertex {v} cannot be ripped: it needs an edge between two faces"))) };
        cut.push(e);
        if !on_rim(*v) {
            cut.extend(onward(e, *v));
        }
    }
    let own = mask(m.vert_count(), &single);
    let (mut out, corner) = cut::tear(m, &cut, |v| degree[v as usize] > 0 || own[v as usize]);
    let mut moved = vec![];
    for c in &lines {
        // corners of the faces on the left and on the right, at both ends of every edge
        let mut sides = [vec![], vec![]];
        let mut lean = [0.0; 2];
        for (i, e) in c.edges.iter().enumerate() {
            let (a, b) = (c.verts[i], t.across(*e, c.verts[i]));
            for x in &t.edge_corners()[*e as usize] {
                let f = t.face_of(*x);
                let s = (m.corner_verts[*x as usize] != a) as usize;
                lean[s] += (m.face_center(f as usize) - (p(a) + p(b)) * 0.5).dot(towards);
                sides[s].extend([a, b].into_iter().filter_map(|v| Some((v, corner[t.corner_at(f, v)? as usize]))));
            }
        }
        let take = (lean[1] > lean[0]) as usize;
        let stay: std::collections::HashSet<(u32, u32)> = sides[1 - take].iter().copied().collect();
        moved.extend(sides[take].iter().filter(|x| !stay.contains(x)).map(|x| x.1));
    }
    for v in &single {
        // the pieces around the vertex, and how far each lies in that direction
        let mut parts: std::collections::BTreeMap<u32, (f32, f32)> = Default::default();
        for c in &t.vert_corners()[*v as usize] {
            let x = parts.entry(corner[*c as usize]).or_default();
            *x = (x.0 + (m.face_center(t.face_of(*c) as usize) - p(*v)).normalize_or_zero().dot(towards), x.1 + 1.0);
        }
        if parts.len() > 1 {
            moved.extend(parts.into_iter().max_by(|a, b| (a.1.0 / a.1.1).total_cmp(&(b.1.0 / b.1.1)).then(b.0.cmp(&a.0))).map(|x| x.0));
        }
    }
    if moved.is_empty() {
        return Err(Error::invalid("nothing came apart here; select edges between two faces, or a vertex on them"));
    }
    let on = mask(out.mesh.vert_count(), &moved);
    out.edges.retain(|e| out.mesh.edges[*e as usize].iter().all(|v| on[*v as usize]));
    out.verts = indices(&on);
    Ok(out)
}
