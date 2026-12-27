//! Moving loops and vertices along the edges beside them, with textures staying where they are.

use super::*;

/// How far to slide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// part of the way to the next vertex, -1 to 1: negative goes to the other side
    Part(f32),
    /// the loop takes the shape of the next loop on that side: every vertex ends equally far from it.
    /// The number is the part of the way for the vertex with the shortest one
    Even(f32),
    /// the same distance everywhere, metres; stops at the next vertex
    Distance(f32),
}
impl Way {
    fn amount(self) -> f32 {
        let (Way::Part(x) | Way::Even(x) | Way::Distance(x)) = self;
        x
    }
    fn with(self, x: f32) -> Way {
        match self {
            Way::Part(_) => Way::Part(x),
            Way::Even(_) => Way::Even(x),
            Way::Distance(_) => Way::Distance(x),
        }
    }
}
/// One vertex and where it goes on a side: corner of the vertex, corner to head for, share.
type Aim = Vec<(u32, u32, f32)>;

/// Slide loops of edges over the surface. Sides: positive is where `towards` points, or else the side
/// the first loop's faces lie on when they run along with it. Also returns the average move.
pub fn slide_edges(m: &Mesh, edges: &[u32], way: Way, towards: Option<Vec3>) -> Result<(Edited, Vec3)> {
    let t = Topo::new(m);
    let sel = mask(m.edge_count(), edges);
    let mut degree = vec![0u32; m.vert_count()];
    for e in indices(&sel) {
        m.edges[e as usize].iter().for_each(|v| degree[*v as usize] += 1);
        let n = t.edge_valence(e);
        if n == 0 || n > 2 {
            return Err(Error::invalid(format!("edge {e} cannot slide: it has {n} faces, not one or two")));
        }
    }
    if let Some(v) = degree.iter().position(|d| *d > 2) {
        return Err(Error::invalid(format!("{} selected edges meet at vertex {v}, so it is unclear where to slide; select single loops, for example {{\"loop\": edge}}", degree[v])));
    }
    let p = |c: u32| m.positions[m.corner_verts[c as usize] as usize];
    let step = |a: &Aim| -> Vec3 { a.iter().map(|(from, to, w)| (p(*to) - p(*from)) * *w).sum() };
    let mut moves: Vec<(u32, [Aim; 2])> = vec![];
    let mut lead = towards;
    for chain in chains(m, &indices(&sel)) {
        let n = chain.edges.len();
        // face on the left and on the right of every edge
        let sides: Vec<[Option<u32>; 2]> = (0..n)
            .map(|i| {
                let c = &t.edge_corners()[chain.edges[i] as usize];
                let along = |c: u32| m.corner_verts[c as usize] == chain.verts[i];
                match c {
                    [a] => if along(*a) { [Some(*a), None] } else { [None, Some(*a)] },
                    [a, b, ..] => if along(*a) || !along(*b) { [Some(*a), Some(*b)] } else { [Some(*b), Some(*a)] },
                    [] => [None, None],
                }
                .map(|c| c.map(|c| t.face_of(c)))
            })
            .collect();
        let mut list: Vec<(u32, [Aim; 2])> = (0..chain.verts.len())
            .map(|i| {
                let v = chain.verts[i];
                let before = if i > 0 { Some(i - 1) } else { chain.closed.then_some(n - 1) };
                let after = (i < n).then_some(i);
                (v, [0, 1].map(|s| aim(&t, v, after.map(|k| (chain.edges[k], sides[k][s])), before.map(|k| (chain.edges[k], sides[k][s])))))
            })
            .collect();
        let mean = |s: usize| -> Vec3 { list.iter().map(|(_, a)| step(&a[s])).sum() };
        let d = mean(0) - mean(1);
        match lead {
            Some(l) if d.dot(l) < 0.0 => list.iter_mut().for_each(|(_, a)| a.swap(0, 1)),
            Some(_) => {}
            None => lead = (d.length() > 1e-6).then_some(d),
        }
        moves.extend(list);
    }
    let x = way.amount();
    let list: Vec<(u32, Aim)> = moves.into_iter().map(|(v, [a, b])| (v, if x < 0.0 { b } else { a })).filter(|x| !x.1.is_empty()).collect();
    if list.is_empty() {
        return Err(Error::invalid("the selected edges have no faces on that side; slide the other way (a negative amount) or pass \"towards\""));
    }
    let (mesh, moved, note) = go(&t, &list, way.with(x.abs()));
    Ok((Edited { edges: indices(&sel), note, ..Edited::new(mesh) }, moved))
}
/// Slide every vertex along that of its edges that points most in the direction `towards`.
pub fn slide_verts(m: &Mesh, verts: &[u32], way: Way, towards: Vec3) -> Result<(Edited, Vec3)> {
    let t = Topo::new(m);
    let x = way.amount();
    let towards = if x < 0.0 { -towards } else { towards };
    let sel = mask(m.vert_count(), verts);
    let mut list = vec![];
    for v in indices(&sel) {
        let from = m.positions[v as usize];
        let best = t.vert_edges()[v as usize]
            .iter()
            .filter(|e| t.edge_valence(**e) > 0)
            .map(|e| (*e, (m.positions[t.across(*e, v) as usize] - from).normalize_or_zero().dot(towards)))
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
        let Some((e, d)) = best else { return Err(Error::invalid(format!("vertex {v} has no edge with a face to slide along"))) };
        if d > 1e-4 {
            list.push((v, along(&t, v, e, 1.0)));
        }
    }
    if list.is_empty() {
        return Err(Error::invalid("no edge of the selected vertices points in that direction; turn \"towards\" around"));
    }
    let (mesh, moved, note) = go(&t, &list, way.with(x.abs()));
    Ok((Edited { verts: indices(&sel), note, ..Edited::new(mesh) }, moved))
}

/// Along edge `e`, in every face that has it.
fn along(t: &Topo, v: u32, e: u32, share: f32) -> Aim {
    let other = t.across(e, v);
    t.edge_faces(e).filter_map(|f| Some((t.corner_at(f, v)?, t.corner_at(f, other)?, share / t.edge_valence(e) as f32))).collect()
}
/// Where vertex `v` of a chain goes on one side: along the edges between the two chain edges there.
fn aim(t: &Topo, v: u32, after: Option<(u32, Option<u32>)>, before: Option<(u32, Option<u32>)>) -> Aim {
    let m = t.m;
    let Some((e, f)) = after.or(before) else { return vec![] };
    let stop = after.and(before).map(|b| b.0);
    let Some(mut f) = f else {
        // nothing beside this edge; the other one may have a face
        return match (after, before) {
            (Some(_), Some((e, Some(f)))) => aim(t, v, Some((e, Some(f))), None),
            _ => vec![],
        };
    };
    let (mut at, mut found) = (e, vec![]);
    for _ in 0..t.vert_edges()[v as usize].len() {
        let Some(n) = t.turn(f, v, at) else { break };
        if Some(n) == stop {
            break;
        }
        found.push(n);
        // the end of a chain takes the first edge
        let next = t.edge_faces(n).find(|g| *g != f);
        let (Some(g), Some(_), 2) = (next, stop, t.edge_valence(n)) else { break };
        (f, at) = (g, n);
    }
    if !found.is_empty() {
        let share = 1.0 / found.len() as f32;
        return found.into_iter().flat_map(|e| along(t, v, e, share)).collect();
    }
    // both chain edges belong to one face: across it
    let Some(c) = t.corner_at(f, v) else { return vec![] };
    let r = m.face_range(f as usize);
    let (next, prev) = (t.next(c), t.prev(c));
    let mut to: Vec<u32> = r.map(|x| x as u32).filter(|x| *x != c && *x != next && *x != prev).collect();
    if to.is_empty() {
        to = vec![next, prev];
    }
    let share = 1.0 / to.len() as f32;
    to.into_iter().map(|x| (c, x, share)).collect()
}
/// Move the vertices, and with them their place in textures and corner colours.
fn go(t: &Topo, list: &[(u32, Aim)], way: Way) -> (Mesh, Vec3, Option<String>) {
    let m = t.m;
    let p = |c: u32| m.positions[m.corner_verts[c as usize] as usize];
    let mut pos = m.positions.to_vec();
    let mut full = 0;
    let mut sum = Vec3::ZERO;
    let ways: Vec<Vec3> = list.iter().map(|(_, a)| a.iter().map(|(from, to, w)| (p(*to) - p(*from)) * *w).sum()).collect();
    let shortest = ways.iter().map(|d| d.length()).fold(f32::INFINITY, f32::min);
    let parts: Vec<f32> = list
        .iter()
        .zip(&ways)
        .map(|((v, _), d)| {
            let k = match way {
                Way::Part(x) => x.min(1.0),
                Way::Even(x) => (1.0 - (1.0 - x) * shortest / d.length().max(1e-20)).clamp(0.0, 1.0),
                Way::Distance(x) => (x / d.length().max(1e-20)).min(1.0),
            };
            full += (k > 0.9999) as usize;
            pos[*v as usize] += d * k;
            sum += d * k;
            k
        })
        .collect();
    let mut out = m.clone();
    set_positions(&mut out, pos);
    for u in out.uv_maps.iter_mut().filter(|u| u.data.len() == m.corner_count()) {
        drag(t, list, &parts, &mut u.data, |a, b| a.distance(b) < 1e-5);
    }
    for c in out.colors.iter_mut().filter(|c| c.domain == Domain::Corner && c.data.len() == m.corner_count()) {
        let mut d: Buf<Vec4> = c.data.iter().map(|x| Vec4::from(*x)).collect::<Vec<_>>().into();
        drag(t, list, &parts, &mut d, |a, b| a.distance(b) < 1e-3);
        c.data = d.iter().map(|x| x.to_array()).collect::<Vec<_>>().into();
    }
    let note = (full > 0).then(|| format!("{full} vertices now lie on their neighbours; mesh.merge {{\"distance\": 0.0001}} joins them"));
    (out, sum / list.len().max(1) as f32, note)
}
/// Corner data goes along with the vertex: every corner that had the value of the side it moves into.
fn drag<T>(t: &Topo, list: &[(u32, Aim)], parts: &[f32], data: &mut Buf<T>, same: impl Fn(T, T) -> bool)
where
    T: Copy + Default + std::ops::Sub<Output = T> + std::ops::Mul<f32, Output = T> + std::ops::Add<Output = T>,
{
    let old = data.clone();
    let data = data.make_mut();
    for ((v, a), k) in list.iter().zip(parts) {
        for c in &t.vert_corners()[*v as usize] {
            let was = old[*c as usize];
            let (mut sum, mut share) = (T::default(), 0.0);
            for (from, to, w) in a.iter().filter(|x| same(old[x.0 as usize], was)) {
                sum = sum + (old[*to as usize] - old[*from as usize]) * *w;
                share += w;
            }
            if share > 0.0 {
                data[*c as usize] = was + sum * (k / share);
            }
        }
    }
}
