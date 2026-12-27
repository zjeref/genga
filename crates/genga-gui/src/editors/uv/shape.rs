//! Changes of a layout that need no solver: align, weld, stitch, mirror, seams.

use super::topo::*;
use genga_core::{glam::{DVec2, IVec2, dvec2, ivec2}, *};

/// The box around the marked corners.
pub fn bounds(uv: &[Vec2], on: &[bool]) -> Option<(Vec2, Vec2)> {
    uv.iter().zip(on).filter(|p| *p.1).map(|p| *p.0).fold(None, |b, p| Some(b.map_or((p, p), |(a, c): (Vec2, Vec2)| (a.min(p), c.max(p)))))
}
/// The mean of the marked points (a point with several corners counts once).
pub fn median(t: &Topo, uv: &[Vec2], on: &[bool]) -> Option<Vec2> {
    let (sum, n) = (0..t.points as u32).map(|p| t.of_point(p)[0] as usize).filter(|c| on[*c]).fold((DVec2::ZERO, 0), |(s, n), c| (s + uv[c].as_dvec2(), n + 1));
    (n > 0).then(|| (sum / n as f64).as_vec2())
}
/// Box of the marked corners of every island.
pub fn island_boxes(t: &Topo, uv: &[Vec2], on: &[bool]) -> Vec<Option<(Vec2, Vec2)>> {
    let mut out: Vec<Option<(Vec2, Vec2)>> = vec![None; t.islands];
    for (c, p) in uv.iter().enumerate().filter(|c| on[c.0]) {
        let i = t.island[t.face_of[c] as usize];
        if i != OFF {
            let b = out[i as usize].get_or_insert((*p, *p));
            *b = (b.0.min(*p), b.1.max(*p));
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// whichever needs less movement
    Auto,
    /// one above the other
    X,
    /// side by side
    Y,
    /// onto the line between the two that are farthest apart
    Line,
}
pub fn align(t: &Topo, uv: &mut [Vec2], on: &[bool], how: Align) {
    let (Some((a, b)), Some(mid)) = (bounds(uv, on), median(t, uv, on)) else { return };
    let how = if how == Align::Auto { if (b - a).x < (b - a).y { Align::X } else { Align::Y } } else { how };
    if how == Align::Line {
        // the ends: farthest from the middle, then farthest from that one
        let far = |from: Vec2| uv.iter().zip(on).filter(|p| *p.1).map(|p| *p.0).max_by(|a, b| a.distance_squared(from).total_cmp(&b.distance_squared(from))).unwrap();
        let p = far(mid);
        let q = far(p);
        let d = q - p;
        if d.length_squared() > 0.0 {
            uv.iter_mut().zip(on).filter(|u| *u.1).for_each(|(u, _)| *u = p + d * ((*u - p).dot(d) / d.length_squared()));
        }
        return;
    }
    for (u, _) in uv.iter_mut().zip(on).filter(|u| *u.1) {
        if how == Align::X { u.x = mid.x } else { u.y = mid.y }
    }
}
/// All marked corners of a vertex of the mesh meet in the middle.
pub fn weld(m: &Mesh, uv: &mut [Vec2], on: &[bool]) -> usize {
    let mut at = vec![(DVec2::ZERO, 0u32); m.vert_count()];
    for c in (0..uv.len()).filter(|c| on[*c]) {
        let a = &mut at[m.corner_verts[c] as usize];
        *a = (a.0 + uv[c].as_dvec2(), a.1 + 1);
    }
    let mut moved = 0;
    for c in (0..uv.len()).filter(|c| on[*c]) {
        let a = at[m.corner_verts[c] as usize];
        let p = (a.0 / a.1 as f64).as_vec2();
        moved += (p.distance(uv[c]) > 1e-6) as usize;
        uv[c] = p;
    }
    moved
}
/// Marked points closer than `distance` meet, whether the mesh is joined there or not.
pub fn merge(t: &Topo, uv: &mut [Vec2], on: &[bool], distance: f32) -> usize {
    let list: Vec<u32> = (0..t.points as u32).filter(|p| on[t.of_point(*p)[0] as usize]).collect();
    let cell = |p: Vec2| (p / distance.max(1e-6)).floor().as_ivec2();
    let mut grid: std::collections::HashMap<IVec2, Vec<u32>> = Default::default();
    let mut sets = Sets::new(list.len());
    let mut n = 0;
    for (i, p) in list.iter().enumerate() {
        let a = uv[t.of_point(*p)[0] as usize];
        let k = cell(a);
        for (x, y) in (-1..=1).flat_map(|x| (-1..=1).map(move |y| (x, y))) {
            for j in grid.get(&(k + ivec2(x, y))).into_iter().flatten() {
                if uv[t.of_point(list[*j as usize])[0] as usize].distance(a) <= distance && sets.root(*j) != sets.root(i as u32) {
                    sets.join(*j, i as u32);
                    n += 1;
                }
            }
        }
        grid.entry(k).or_default().push(i as u32);
    }
    let mut sum = vec![(DVec2::ZERO, 0u32); list.len()];
    for (i, p) in list.iter().enumerate() {
        let s = &mut sum[sets.root(i as u32) as usize];
        *s = (s.0 + uv[t.of_point(*p)[0] as usize].as_dvec2(), s.1 + 1);
    }
    for (i, p) in list.iter().enumerate() {
        let s = sum[sets.root(i as u32) as usize];
        t.of_point(*p).iter().for_each(|c| uv[*c as usize] = (s.0 / s.1 as f64).as_vec2());
    }
    n
}
/// Join islands along the marked edges: the smaller one is turned, sized and moved so that its side of
/// the cut lies on the other side, then the points meet. Returns how many edges were joined.
pub fn stitch(m: &Mesh, t: &Topo, uv: &mut [Vec2], edges: &[bool]) -> usize {
    // both sides of every cut: corner that starts the edge in one face, and in the other
    let mut by_edge: std::collections::HashMap<u32, Vec<u32>> = Default::default();
    for l in t.lines.iter().filter(|l| l[1] == OFF) {
        by_edge.entry(m.corner_edges[l[0] as usize]).or_default().push(l[0]);
    }
    let mut cuts: Vec<(u32, u32)> = by_edge.into_values().filter(|v| v.len() == 2 && v.iter().any(|c| edges[*c as usize])).map(|v| (v[0], v[1])).collect();
    cuts.sort_unstable();
    let mut faces: Vec<Vec<u32>> = vec![vec![]; t.islands];
    for (f, i) in t.island.iter().enumerate().filter(|i| *i.1 != OFF) {
        faces[*i as usize].push(f as u32);
    }
    let mut group: Vec<usize> = (0..t.islands).collect();
    let of = |group: &[usize], c: u32| group[t.island[t.face_of[c as usize] as usize] as usize];
    // the ends of an edge seen from both sides, matched by vertex
    let ends = |a: u32, b: u32| {
        let (a2, b2) = (t.next(m, a), t.next(m, b));
        if m.corner_verts[a as usize] == m.corner_verts[b as usize] { [(a, b), (a2, b2)] } else { [(a, b2), (a2, b)] }
    };
    loop {
        // the pair of islands with the longest common cut first
        let mut pairs: std::collections::BTreeMap<(usize, usize), f32> = Default::default();
        for (a, b) in &cuts {
            let (i, j) = (of(&group, *a), of(&group, *b));
            if i != j {
                *pairs.entry((i.min(j), i.max(j))).or_default() += uv[*a as usize].distance(uv[t.next(m, *a) as usize]);
            }
        }
        let Some((i, j)) = pairs.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|p| p.0) else { break };
        let (stay, go) = if faces[i].len() >= faces[j].len() { (i, j) } else { (j, i) };
        // least squares: turn, size and shift of `go`
        let mut list: Vec<(DVec2, DVec2)> = vec![];
        for (a, b) in &cuts {
            let (a, b) = if of(&group, *a) == stay { (*a, *b) } else { (*b, *a) };
            if of(&group, a) == stay && of(&group, b) == go {
                list.extend(ends(a, b).map(|(a, b)| (uv[b as usize].as_dvec2(), uv[a as usize].as_dvec2())));
            }
        }
        let n = list.len() as f64;
        let (p, q) = list.iter().fold((DVec2::ZERO, DVec2::ZERO), |s, l| (s.0 + l.0 / n, s.1 + l.1 / n));
        let (mut re, mut im, mut size) = (0.0, 0.0, 0.0);
        for (a, b) in &list {
            let (a, b) = (*a - p, *b - q);
            re += a.dot(b);
            im += a.perp_dot(b);
            size += a.length_squared();
        }
        let (re, im) = if size > 1e-18 && (re, im) != (0.0, 0.0) { (re / size, im / size) } else { (1.0, 0.0) };
        for f in std::mem::take(&mut faces[go]) {
            for c in m.face_range(f as usize) {
                let d = uv[c].as_dvec2() - p;
                uv[c] = (q + dvec2(d.x * re - d.y * im, d.x * im + d.y * re)).as_vec2();
            }
            faces[stay].push(f);
        }
        group.iter_mut().filter(|g| **g == go).for_each(|g| *g = stay);
    }
    // close what is left of the gaps
    let mut sets = Sets::new(uv.len());
    for (a, b) in &cuts {
        ends(*a, *b).iter().for_each(|(a, b)| sets.join(*a, *b));
    }
    for p in 0..t.points as u32 {
        let l = t.of_point(p);
        l.iter().for_each(|c| sets.join(l[0], *c));
    }
    let mut sum: std::collections::HashMap<u32, (DVec2, u32)> = Default::default();
    for c in (0..uv.len()).filter(|c| t.point[*c] != OFF) {
        let s = sum.entry(sets.root(c as u32)).or_default();
        *s = (s.0 + uv[c].as_dvec2(), s.1 + 1);
    }
    for c in (0..uv.len()).filter(|c| t.point[*c] != OFF) {
        let s = sum[&sets.root(c as u32)];
        if s.1 > 1 {
            uv[c] = (s.0 / s.1 as f64).as_vec2();
        }
    }
    cuts.len()
}
/// Turn (radians) and scale around a point.
pub fn turn(p: Vec2, pivot: Vec2, angle: f32, scale: Vec2) -> Vec2 {
    let d = (p - pivot) * scale;
    let (s, c) = angle.sin_cos();
    pivot + vec2(d.x * c - d.y * s, d.x * s + d.y * c)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn quads() -> (Mesh, Vec<Vec2>) {
        let p = [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.0, 1.0), (1.0, 1.0), (2.0, 1.0)];
        let m = Mesh::from_polygons(p.iter().map(|p| vec3(p.0, p.1, 0.0)).collect(), &[[0u32, 1, 4, 3], [1, 2, 5, 4]], &[]).unwrap();
        let uv = m.corner_verts.iter().map(|v| m.positions[*v as usize].truncate() * 0.25).collect();
        (m, uv)
    }
    #[test]
    fn stitch_brings_an_island_back() {
        let (m, flat) = quads();
        let mut uv = flat.clone();
        for c in m.face_range(1) {
            uv[c] = turn(uv[c], vec2(0.3, 0.3), 1.1, Vec2::splat(1.7)) + vec2(0.4, -0.2);
        }
        let t = Topo::new(&m, &uv, false);
        assert_eq!(t.islands, 2);
        assert_eq!(stitch(&m, &t, &mut uv, &vec![true; 8]), 1);
        assert_eq!(Topo::new(&m, &uv, false).islands, 1);
        assert!(uv.iter().zip(&flat).all(|(a, b)| a.distance(*b) < 1e-5), "{uv:?}");
    }
    #[test]
    fn weld_merge_align() {
        let (m, mut uv) = quads();
        let all = vec![true; 8];
        m.face_range(1).for_each(|c| uv[c].x += 0.01);
        let t = Topo::new(&m, &uv, false);
        let mut a = uv.clone();
        assert_eq!(weld(&m, &mut a, &all), 4);
        assert_eq!(Topo::new(&m, &a, false).islands, 1);
        let mut a = uv.clone();
        assert_eq!(merge(&t, &mut a, &all, 0.02), 2);
        assert!((a[1].x - 0.255).abs() < 1e-6);
        assert_eq!(merge(&t, &mut uv.clone(), &all, 0.005), 0);
        align(&t, &mut uv, &all, Align::Auto);
        let (lo, hi) = bounds(&uv, &all).unwrap();
        assert!(hi.y - lo.y < 1e-6 && hi.x > 0.5, "wider than high: becomes a row");
    }
}
