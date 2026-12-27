//! Projections and layouts that follow from the shape of the faces alone.

use super::*;
use std::collections::{HashSet, VecDeque};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

fn at(m: &Mesh, c: usize) -> Vec3 {
    m.positions[m.corner_verts[c] as usize]
}
/// Flat projection: `right` and `up` give the directions and, by their length, UV per metre.
pub fn project_flat(m: &Mesh, uv: &mut [Vec2], faces: &[u32], origin: Vec3, right: Vec3, up: Vec3) {
    for f in faces {
        for c in m.face_range(*f as usize) {
            let p = at(m, c) - origin;
            uv[c] = vec2(p.dot(right), p.dot(up)) + 0.5;
        }
    }
}
/// Through a camera or the current view: what fills the picture fills the UV square. Points behind
/// the eye stay as they are; returns how many corners that were.
pub fn project_view(m: &Mesh, uv: &mut [Vec2], faces: &[u32], to_clip: &Mat4) -> usize {
    let mut behind = 0;
    for f in faces {
        for c in m.face_range(*f as usize) {
            let q = *to_clip * at(m, c).extend(1.0);
            if q.w > 1e-6 {
                uv[c] = vec2(q.x, q.y) / q.w * 0.5 + 0.5;
            } else {
                behind += 1;
            }
        }
    }
    behind
}
/// Six flat projections, each face from the side it looks to. `size` metres fill the square. Never
/// mirrored: text on the texture can be read from outside.
pub fn project_cube(m: &Mesh, uv: &mut [Vec2], faces: &[u32], center: Vec3, size: f32) {
    let k = 1.0 / if size.abs() > 1e-9 { size } else { 1.0 };
    for f in faces {
        let n = m.face_normal_raw(*f as usize);
        let a = n.abs();
        // a hair of preference for z, then y, so that 45 degree faces do not flicker
        let (r, u) = if a.z >= a.x * 0.9999 && a.z >= a.y * 0.9999 {
            (Vec3::X * n.z.signum(), Vec3::Y)
        } else if a.y >= a.x * 0.9999 {
            (Vec3::X * -n.y.signum(), Vec3::Z)
        } else {
            (Vec3::Y * n.x.signum(), Vec3::Z)
        };
        project_flat(m, uv, &[*f], center, r * k, u * k);
    }
}
/// Around an axis: u goes once around, v runs along it from 0 to 1. With `caps`, faces that look
/// along the axis get a flat projection of their own instead of being squeezed into a line.
pub fn project_cylinder(m: &Mesh, uv: &mut [Vec2], faces: &[u32], center: Vec3, axis: Vec3, caps: bool) {
    let (x, y, axis) = around(axis);
    let h = |p: Vec3| (p - center).dot(axis);
    let (lo, hi, r) = faces.iter().flat_map(|f| m.face_verts(*f as usize)).fold((f32::INFINITY, f32::NEG_INFINITY, 0f32), |b, v| {
        let p = m.positions[*v as usize];
        (b.0.min(h(p)), b.1.max(h(p)), b.2.max((p - center).reject_from_normalized(axis).length()))
    });
    let tall = (hi - lo).max(1e-9);
    for f in faces {
        let n = m.face_normal_raw(*f as usize).normalize_or_zero().dot(axis);
        if caps && n.abs() > 0.7 {
            let k = 0.5 / r.max(1e-9);
            project_flat(m, uv, &[*f], center, x * k * n.signum(), y * k);
            continue;
        }
        wrap(m, uv, *f, |p| { let d = p - center; (d.dot(x), d.dot(y), (h(p) - lo) / tall) });
    }
}
/// Longitude and latitude, seen from `center`.
pub fn project_sphere(m: &Mesh, uv: &mut [Vec2], faces: &[u32], center: Vec3, axis: Vec3) {
    let (x, y, axis) = around(axis);
    for f in faces {
        wrap(m, uv, *f, |p| { let d = p - center; (d.dot(x), d.dot(y), d.normalize_or(axis).dot(axis).clamp(-1.0, 1.0).asin() / PI + 0.5) });
    }
}
/// Axes across a direction; for z they are x and y, so that u starts at the back.
fn around(axis: Vec3) -> (Vec3, Vec3, Vec3) {
    let a = axis.normalize_or(Vec3::Z);
    let x = if a.x.abs() > 0.9 { Vec3::Y } else { Vec3::X };
    let x = x.reject_from_normalized(a).normalize();
    (x, a.cross(x), a)
}
/// Angles of one face without a jump inside it. A corner on the axis takes the middle of the others.
fn wrap(m: &Mesh, uv: &mut [Vec2], f: u32, place: impl Fn(Vec3) -> (f32, f32, f32)) {
    let r = m.face_range(f as usize);
    let p: Vec<_> = r.clone().map(|c| place(at(m, c))).collect();
    let big = p.iter().map(|p| p.0.abs().max(p.1.abs())).fold(0.0, f32::max);
    let on_axis = |i: usize| p[i].0.hypot(p[i].1) <= big * 1e-4;
    // -y (front) in the middle of the square
    let angle = |x: f32, y: f32| (y.atan2(x) + FRAC_PI_2).rem_euclid(TAU) / TAU;
    let mid = p.iter().fold(Vec2::ZERO, |s, p| s + vec2(p.0, p.1).normalize_or_zero());
    let home = (angle(mid.x, mid.y) + 0.5).fract();
    let mut u: Vec<f32> = (0..p.len()).map(|i| { let a = (angle(p[i].0, p[i].1) + 0.5).fract(); a + (home - a).round() }).collect();
    for i in (0..p.len()).filter(|i| on_axis(*i)) {
        let (a, b) = ((0..p.len()).map(|k| (i + p.len() - 1 - k) % p.len()).find(|k| !on_axis(*k)), (0..p.len()).map(|k| (i + 1 + k) % p.len()).find(|k| !on_axis(*k)));
        u[i] = match (a, b) { (Some(a), Some(b)) => (u[a] + u[b]) * 0.5, _ => 0.5 };
    }
    // faces beyond the edge of the square go to the other side
    let shift = u.iter().sum::<f32>() / u.len() as f32;
    let shift = -shift.floor();
    r.zip(u).zip(&p).for_each(|((c, u), p)| uv[c] = vec2(u + shift, p.2));
}

/// Every face for itself, laid flat with its longest edge horizontal. For light maps; pack afterwards.
pub fn project_faces(m: &Mesh, uv: &mut [Vec2], faces: &[u32], size: Vec3) {
    // every face in a cell of its own, or neighbours would still hang together
    let cell = faces.iter().map(|f| { let mut b = Aabb::EMPTY; m.face_verts(*f as usize).iter().for_each(|v| b.add(m.positions[*v as usize] * size)); b.size().length() }).fold(0.0, f32::max) * 1.1;
    let row = (faces.len() as f32).sqrt().ceil().max(1.0) as usize;
    for (i, f) in faces.iter().enumerate() {
        let to = vec2((i % row) as f32, (i / row) as f32) * cell;
        let r = m.face_range(*f as usize);
        let p: Vec<Vec3> = r.clone().map(|c| at(m, c) * size).collect();
        let n = crate::edit::loop_normal(&p).normalize_or(Vec3::Z);
        let k = (0..p.len()).max_by(|a, b| p[*a].distance(p[(a + 1) % p.len()]).total_cmp(&p[*b].distance(p[(b + 1) % p.len()])).then(b.cmp(a))).unwrap_or(0);
        let x = (p[(k + 1) % p.len()] - p[k]).normalize_or(n.any_orthonormal_vector());
        let y = n.cross(x);
        r.zip(&p).for_each(|(c, q)| uv[c] = to + vec2((*q - p[0]).dot(x), (*q - p[0]).dot(y)));
    }
}

/// Group faces that look roughly the same way and project every connected group flat along its own
/// average direction ("smart UV project"). No face is tilted more than `angle` (radians) against its
/// projection. Returns the number of islands; pack them afterwards.
pub fn project_smart(t: &Topo, uv: &mut [Vec2], chosen: Option<&[bool]>, angle: f32, size: Vec3) -> usize {
    let m = t.m;
    let faces: Vec<u32> = (0..m.face_count() as u32).filter(|f| chosen.is_none_or(|c| c[*f as usize])).collect();
    let raw: Vec<Vec3> = faces.par_iter().with_min_len(2048).map(|f| { let v = m.face_verts(*f as usize); let p: Vec<Vec3> = v.iter().map(|v| m.positions[*v as usize] * size).collect(); crate::edit::loop_normal(&p) }).collect();
    let angle = angle.clamp(0.01, 89f32.to_radians());
    let (wide, near) = (angle.cos(), (angle * 0.6).cos());
    let mut order: Vec<u32> = (0..faces.len() as u32).collect();
    order.sort_by(|a, b| raw[*b as usize].length_squared().total_cmp(&raw[*a as usize].length_squared()).then(a.cmp(b)));
    // directions, starting with the biggest face; each takes what lies close to it and settles in the middle
    let mut dirs: Vec<Vec3> = vec![];
    let normal: Vec<Vec3> = raw.iter().map(|n| n.normalize_or_zero()).collect();
    let mut left = order;
    while let Some(first) = left.iter().find(|i| normal[**i as usize] != Vec3::ZERO).copied() {
        let mut d = normal[first as usize];
        for _ in 0..3 {
            let sum: Vec3 = left.par_iter().with_min_len(4096).filter(|i| normal[**i as usize].dot(d) > near).map(|i| raw[*i as usize]).sum();
            let new = sum.normalize_or(d);
            if new.dot(normal[first as usize]) < near {
                break;
            }
            d = new;
        }
        dirs.push(d);
        left.retain(|i| normal[*i as usize].dot(d) <= near && *i != first && normal[*i as usize] != Vec3::ZERO);
        if dirs.len() > 512 {
            break;
        }
    }
    if dirs.is_empty() {
        dirs.push(Vec3::Z);
    }
    let mut group = vec![NONE; m.face_count()];
    let best: Vec<u32> = normal.par_iter().with_min_len(2048).map(|n| (0..dirs.len()).max_by(|a, b| n.dot(dirs[*a]).total_cmp(&n.dot(dirs[*b])).then(b.cmp(a))).unwrap_or(0) as u32).collect();
    faces.iter().zip(best).for_each(|(f, g)| group[*f as usize] = g);
    // crumbs join the neighbour they share most border with, if they fit
    let mut index = vec![0u32; m.face_count()];
    faces.iter().zip(0..).for_each(|(f, i)| index[*f as usize] = i);
    let seam = |e: u32| m.edge_seam.get(e as usize).is_some_and(|s| *s != 0);
    for _ in 0..3 {
        let c = Charts::new(t, chosen, |e, a, b| seam(e) || group[t.face_of(a) as usize] != group[t.face_of(b) as usize]);
        let total: f32 = raw.iter().map(|n| n.length()).sum();
        let mut changed = false;
        for (k, list) in c.faces.iter().enumerate() {
            let area: f32 = list.iter().map(|f| raw[index[*f as usize] as usize].length()).sum();
            if list.len() > 4 && area > total * 0.002 {
                continue;
            }
            let mut near: std::collections::BTreeMap<u32, f32> = Default::default();
            for x in c.border(t, k) {
                let e = m.corner_edges[x as usize];
                for g in t.edge_faces(e).filter(|g| c.of[*g as usize] != NONE && c.of[*g as usize] != k as u32 && !seam(e)) {
                    let [a, b] = m.edges[e as usize];
                    *near.entry(group[g as usize]).or_default() += m.positions[a as usize].distance(m.positions[b as usize]);
                }
            }
            near.retain(|g, _| list.iter().all(|f| normal[index[*f as usize] as usize].dot(dirs[*g as usize]) > wide || normal[index[*f as usize] as usize] == Vec3::ZERO));
            if let Some((g, _)) = near.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
                changed |= group[list[0] as usize] != g;
                list.iter().for_each(|f| group[*f as usize] = g);
            }
        }
        if !changed {
            break;
        }
    }
    let c = Charts::new(t, chosen, |e, a, b| seam(e) || group[t.face_of(a) as usize] != group[t.face_of(b) as usize]);
    for list in &c.faces {
        let own: Vec3 = list.iter().map(|f| raw[index[*f as usize] as usize]).sum::<Vec3>().normalize_or(Vec3::Z);
        let fits = list.iter().all(|f| { let n = normal[index[*f as usize] as usize]; n == Vec3::ZERO || n.dot(own) > wide });
        let d = if fits { own } else { dirs[group[list[0] as usize] as usize] };
        // up on the mesh is up in the layout
        let y = Vec3::Z.reject_from_normalized(d).try_normalize().filter(|_| d.z.abs() < 0.99).unwrap_or(Vec3::Y.reject_from_normalized(d).normalize_or(Vec3::X));
        let x = y.cross(d);
        for f in list {
            for c in m.face_range(*f as usize) {
                let p = at(m, c) * size;
                uv[c] = vec2(p.dot(x), p.dot(y));
            }
        }
    }
    // a surface that winds over itself lies on itself now
    let cuts: Vec<Vec<Vec<u32>>> = c.faces.par_iter().map(|list| unfold(t, uv, list)).collect();
    let mut n = 0;
    for pieces in &cuts {
        n += pieces.len();
        let (lo, hi) = super::bounds(m, uv, &pieces.concat());
        for (k, piece) in pieces.iter().enumerate().skip(1) {
            for c in piece.iter().flat_map(|f| m.face_range(*f as usize)) {
                uv[c].x += (hi.x - lo.x).max(1e-6) * 1.1 * k as f32;
            }
        }
    }
    n
}
/// The faces of a flat piece in groups in which no face covers another one. Each grows from its largest face.
fn unfold(t: &Topo, uv: &[Vec2], list: &[u32]) -> Vec<Vec<u32>> {
    let m = t.m;
    let shape = |f: u32| -> Vec<[Vec2; 3]> { let r = m.face_range(f as usize); (r.start + 1..r.end - 1).map(|c| [uv[r.start], uv[c], uv[c + 1]]).filter(|t| (t[1] - t[0]).perp_dot(t[2] - t[0]).abs() > 1e-14).collect() };
    let area = |f: u32| shape(f).iter().map(|t| (t[1] - t[0]).perp_dot(t[2] - t[0]).abs()).sum::<f32>();
    // neighbours only touch: less than this part of the smaller one does not count
    let covers = |a: &[Vec2; 3], b: &[Vec2; 3]| {
        [a, b].iter().all(|t| {
            (0..3).all(|i| {
                let n = (t[(i + 1) % 3] - t[i]).perp().normalize_or_zero();
                let span = |t: &[Vec2; 3]| t.iter().map(|p| p.dot(n)).fold((f32::MAX, f32::MIN), |s, d| (s.0.min(d), s.1.max(d)));
                let (p, q) = (span(a), span(b));
                p.1.min(q.1) - p.0.max(q.0) > 0.03 * (p.1 - p.0).min(q.1 - q.0)
            })
        })
    };
    let (lo, hi) = super::bounds(m, uv, list);
    let cell = ((hi - lo).element_product() / list.len() as f32).sqrt().max((hi - lo).max_element() / 512.0).max(1e-9) * 1.5;
    let cells = |a: Vec2, b: Vec2| { let (a, b) = (((a - lo) / cell).as_ivec2(), ((b - lo) / cell).as_ivec2()); (a.y..=b.y).flat_map(move |y| (a.x..=b.x).map(move |x| (x, y))) };
    let mut rest: std::collections::BTreeSet<u32> = list.iter().copied().collect();
    let mut order: Vec<u32> = list.to_vec();
    order.sort_by(|a, b| area(*b).total_cmp(&area(*a)).then(a.cmp(b)));
    let mut out = vec![];
    for first in order {
        if !rest.contains(&first) {
            continue;
        }
        let mut grid: std::collections::HashMap<(i32, i32), Vec<[Vec2; 3]>> = Default::default();
        let (mut piece, mut open, mut seen) = (vec![], VecDeque::from([first]), HashSet::from([first]));
        while let Some(f) = open.pop_front() {
            let own = shape(f);
            let at = |t: &[Vec2; 3]| cells(t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
            if own.iter().any(|t| at(t).any(|c| grid.get(&c).is_some_and(|l| l.iter().any(|o| covers(t, o))))) {
                continue;
            }
            own.iter().for_each(|t| at(t).for_each(|c| grid.entry(c).or_default().push(*t)));
            rest.remove(&f);
            piece.push(f);
            for e in m.face_range(f as usize).map(|c| m.corner_edges[c]) {
                open.extend(t.edge_faces(e).filter(|g| rest.contains(g) && seen.insert(*g)));
            }
        }
        out.push(piece);
    }
    out
}

/// How [`follow_quads`] sizes the quads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Follow {
    /// all as big as the first one
    Even,
    /// by the length of their edges
    Length,
    /// by the average length of the edges across each row, so rows stay straight
    #[default]
    LengthAverage,
}
/// Lay out quads as a straight grid that continues the UVs of `active`. Returns the faces reached:
/// connected quads not separated by seams.
pub fn follow_quads(t: &Topo, uv: &mut [Vec2], active: u32, chosen: Option<&[bool]>, mode: Follow) -> Result<Vec<u32>> {
    let m = t.m;
    let quad = |f: u32| m.face_range(f as usize).len() == 4;
    if active as usize >= m.face_count() {
        return Err(Error::invalid(format!("there is no face {active}; the mesh has {}", m.face_count())));
    }
    if !quad(active) {
        return Err(Error::invalid(format!("face {active} has {} corners; the layout can only be continued from a face with four", m.face_range(active as usize).len())));
    }
    let r = m.face_range(active as usize).start;
    let a = face_uv_area(m, uv, active);
    if a.abs() < 1e-12 || chosen.is_some_and(|c| !c[active as usize]) {
        // without a layout yet: a rectangle of the quad's own size
        let e = |i: usize| at(m, r + i).distance(at(m, r + (i + 1) % 4));
        let (w, h) = ((e(0) + e(2)) * 0.5, (e(1) + e(3)) * 0.5);
        [vec2(0.0, 0.0), vec2(w, 0.0), vec2(w, h), vec2(0.0, h)].iter().enumerate().for_each(|(i, p)| uv[r + i] = *p);
    }
    let length = |e: u32| { let [a, b] = m.edges[e as usize]; m.positions[a as usize].distance(m.positions[b as usize]) };
    let mut even = vec![0f32; if mode == Follow::LengthAverage { m.edge_count() } else { 0 }];
    if mode == Follow::LengthAverage {
        for e in 0..m.edge_count() as u32 {
            if even[e as usize] == 0.0 {
                let ring = t.edge_ring(e).0;
                let mean = ring.iter().map(|e| length(*e)).sum::<f32>() / ring.len() as f32;
                ring.iter().for_each(|e| even[*e as usize] = mean);
            }
        }
    }
    let size = |e: u32| match mode { Follow::Even => 1.0, Follow::Length => length(e), Follow::LengthAverage => even[e as usize] };
    let mut seen = HashSet::from([active]);
    let mut todo = VecDeque::from([active]);
    let mut out = vec![];
    while let Some(f) = todo.pop_front() {
        out.push(f);
        let s = m.face_range(f as usize).start;
        for i in 0..4 {
            let c = s + i;
            let e = m.corner_edges[c];
            let [x, y] = t.edge_corners()[e as usize] else { continue };
            let o = if x as usize == c { y } else { x } as usize;
            let g = t.face_of(o as u32);
            if !quad(g) || m.edge_seam.get(e as usize).is_some_and(|s| *s != 0) || m.corner_verts[o] == m.corner_verts[c] || chosen.is_some_and(|c| !c[g as usize]) || !seen.insert(g) {
                continue;
            }
            // the neighbour starts at our edge and goes on in the direction of our sides
            let (a, b) = (uv[c], uv[s + (i + 1) % 4]);
            let (back_a, back_b) = (uv[s + (i + 3) % 4], uv[s + (i + 2) % 4]);
            let gs = m.face_range(g as usize).start;
            let k = o - gs;
            let (side_a, side_b) = (m.corner_edges[gs + (k + 1) % 4], m.corner_edges[gs + (k + 3) % 4]);
            let (from_a, from_b) = (m.corner_edges[s + (i + 3) % 4], m.corner_edges[s + (i + 1) % 4]);
            let ratio = |n: u32, o: u32| { let l = size(o); if l > 1e-12 { size(n) / l } else { 1.0 } };
            uv[gs + k] = b;
            uv[gs + (k + 1) % 4] = a;
            uv[gs + (k + 2) % 4] = a + (a - back_a) * ratio(side_a, from_a);
            uv[gs + (k + 3) % 4] = b + (b - back_b) * ratio(side_b, from_b);
            todo.push_back(g);
        }
    }
    Ok(out)
}
