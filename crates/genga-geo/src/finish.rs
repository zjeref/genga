//! From modelled pieces to one light mesh for a game: faces nobody sees go, normals follow the big
//! faces, hard edges catch light.

use crate::{bvh::MeshBvh, edit::{Delete, delete}, topo::*};
use genga_core::{glam::{DVec3, UVec3, dvec3, uvec3}, *};
use rayon::prelude::*;

/// Edges that light breaks at: marked sharp, beside a flat face, or bent by more than `angle` (radians).
pub fn hard_edges(t: &Topo, angle: f32) -> Vec<bool> {
    let m = t.m;
    let n = m.face_normals();
    let cos = angle.cos();
    (0..m.edge_count() as u32)
        .into_par_iter()
        .with_min_len(1024)
        .map(|e| {
            let f: Vec<u32> = t.edge_faces(e).collect();
            let [a, b] = f[..] else { return true };
            m.edge_sharp.get(e as usize).is_some_and(|s| *s != 0) || !m.is_smooth(a as usize) || !m.is_smooth(b as usize) || n[a as usize].dot(n[b as usize]) < cos
        })
        .collect()
}

/// One normal for each corner, the big faces count most: flat sides stay flat and only the narrow
/// faces of a bevel bend the light.
pub fn weigh_normals(m: &mut Mesh, angle: f32) {
    let t = Topo::new(m);
    let hard = hard_edges(&t, angle);
    let mut fans = Union::new(m.corner_count());
    for e in 0..m.edge_count() as u32 {
        if hard[e as usize] {
            continue;
        }
        let c = &t.edge_corners()[e as usize];
        let [a, b] = c[..] else { continue };
        // the corners at both ends of the edge, one in each face
        if m.corner_verts[a as usize] == m.corner_verts[b as usize] {
            fans.join(a, b);
            fans.join(t.next(a), t.next(b));
        } else {
            fans.join(a, t.next(b));
            fans.join(t.next(a), b);
        }
    }
    let (of, n) = fans.groups();
    let mut sum = vec![Vec3::ZERO; n];
    let raw: Vec<Vec3> = (0..m.face_count()).map(|f| m.face_normal_raw(f)).collect();
    let face = t.corner_face();
    for c in 0..m.corner_count() {
        let (p, a, b) = {
            let at = |c: u32| m.positions[m.corner_verts[c as usize] as usize];
            (at(c as u32), at(t.prev(c as u32)), at(t.next(c as u32)))
        };
        let bend = (a - p).normalize_or_zero().dot((b - p).normalize_or_zero()).clamp(-1.0, 1.0).acos();
        sum[of[c] as usize] += raw[face[c] as usize] * bend;
    }
    let normals: Vec<Vec3> = (0..m.corner_count()).map(|c| sum[of[c] as usize].normalize_or(raw[face[c] as usize].normalize_or(Vec3::Z))).collect();
    m.corner_normals = normals.into();
    m.edge_sharp = hard.iter().map(|h| *h as u8).collect();
    m.set_smooth(true);
}

/// Cut the islands of a UV layout that are longer than `most` between their faces: one long blade
/// would make everything else small.
pub fn split_long(t: &Topo, uv: &mut [Vec2], most: f32) {
    let charts = crate::uv::Charts::of_layout(t, uv, None);
    let far = uv.iter().fold(0f32, |a, p| a.max(p.abs().max_element())) * 2.0 + 1.0;
    let mut moved = 0.0;
    for faces in charts.faces.iter().filter(|f| f.len() > 1) {
        let mids: Vec<Vec2> = faces.iter().map(|f| { let r = t.m.face_range(*f as usize); let n = r.len() as f32; uv[r].iter().sum::<Vec2>() / n }).collect();
        let points = || faces.iter().flat_map(|f| t.m.face_range(*f as usize)).map(|c| uv[c]);
        // its long direction
        let mid = points().sum::<Vec2>() / points().count() as f32;
        let (xx, xy, yy) = points().map(|p| p - mid).fold((0.0, 0.0, 0.0), |a, p| (a.0 + p.x * p.x, a.1 + p.x * p.y, a.2 + p.y * p.y));
        let way = Vec2::from_angle(0.5 * (2.0 * xy as f32).atan2(xx - yy));
        let (lo, hi) = points().map(|p| p.dot(way)).fold((f32::MAX, f32::MIN), |a, d| (a.0.min(d), a.1.max(d)));
        let n = ((hi - lo) / most).ceil();
        if n < 2.0 {
            continue;
        }
        for (f, m) in faces.iter().zip(&mids) {
            let k = ((m.dot(way) - lo) / (hi - lo) * n).floor().clamp(0.0, n - 1.0);
            if k > 0.0 {
                t.m.face_range(*f as usize).for_each(|c| uv[c].y += far * (moved + k));
            }
        }
        moved += n;
    }
}

/// Give islands that are mostly hidden, like the mortar behind the stones of a wall, fewer pixels. `sharp`: what
/// else each face should have, 1 = as many as the rest.
pub fn shrink_hidden(t: &Topo, uv: &mut [Vec2], seen: &[f32], sharp: &[f32]) {
    for faces in crate::uv::Charts::of_layout(t, uv, None).faces {
        let most = |of: &[f32]| faces.iter().map(|f| of[*f as usize]).fold(0.0, f32::max);
        let k = (most(seen).sqrt() * 1.25).clamp(0.3, 1.0) * most(sharp);
        if k != 1.0 { faces.iter().flat_map(|f| t.m.face_range(*f as usize)).for_each(|c| uv[c] *= k) }
    }
}

/// Which pieces hang together: their surfaces cross or come within `near` of each other. Gives every
/// piece the number of its group; 0 is the group with most pieces.
pub fn touching(pieces: &[Mesh], near: f32) -> Vec<usize> {
    let trees: Vec<MeshBvh> = pieces.par_iter().map(MeshBvh::new).collect();
    let boxes: Vec<Aabb> = pieces.iter().map(|m| m.bounds()).collect();
    let meets = |a: usize, b: usize| {
        let (m, t) = (&pieces[a], &trees[b]);
        let step = m.edges.len() / 3000 + 1;
        m.edges.iter().step_by(step).any(|e| {
            let [p, q] = e.map(|v| m.positions[v as usize]);
            t.nearest(p, near).is_some() || t.nearest(q, near).is_some() || t.ray(p, q - p, 1.0).is_some()
        }) || t.contains(m.positions[0])
    };
    let mut of: Vec<usize> = (0..pieces.len()).collect();
    for a in 0..pieces.len() {
        for b in a + 1..pieces.len() {
            let apart = (boxes[a].min - near).cmpgt(boxes[b].max).any() || (boxes[b].min - near).cmpgt(boxes[a].max).any();
            if of[a] != of[b] && !apart && (meets(a, b) || meets(b, a)) {
                let (keep, gone) = (of[a], of[b]);
                of.iter_mut().filter(|g| **g == gone).for_each(|g| *g = keep);
            }
        }
    }
    let mut groups: Vec<(usize, usize)> = vec![];
    for g in &of {
        match groups.iter_mut().find(|x| x.0 == *g) { Some(x) => x.1 += 1, None => groups.push((*g, 1)) }
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.1));
    of.iter().map(|g| groups.iter().position(|x| x.0 == *g).unwrap()).collect()
}

/// Remove the faces that cannot be seen from anywhere outside: what lies inside other pieces or
/// between them. Returns how many went.
pub fn drop_covered(m: &Mesh) -> (Mesh, usize) {
    let list: Vec<u32> = covered(m).iter().enumerate().filter(|(_, c)| **c).map(|(f, _)| f as u32).collect();
    if list.is_empty() { (m.clone(), 0) } else { (delete(m, Delete::Faces, &list).mesh, list.len()) }
}
/// Which faces cannot be seen from anywhere outside.
pub fn covered(m: &Mesh) -> Vec<bool> {
    seen(m).iter().map(|s| *s == 0.0).collect()
}
/// How much of every face can be seen from somewhere outside, 0 to 1.
pub fn seen(m: &Mesh) -> Vec<f32> {
    seen_where(m, &[]).into_iter().map(|s| s.0).collect()
}
/// The same, and one bit for each of 64 places on the face: can it be seen there? Faces of the same shape have
/// the same places, so that one can tell whether two of them are covered alike. `clear`: faces of glass, which hide
/// nothing (empty: none).
pub fn seen_where(m: &Mesh, clear: &[bool]) -> Vec<(f32, u64)> {
    let glass: Vec<u32> = (0..clear.len() as u32).filter(|f| clear[*f as usize]).collect();
    let tree = if glass.is_empty() { MeshBvh::new(m) } else { MeshBvh::new(&delete(m, Delete::Faces, &glass).mesh) };
    let size = m.bounds().size().length();
    let far = size * 2.0;
    let (tris, of) = m.triangulate();
    let mut own: Vec<Vec<[Vec3; 3]>> = vec![vec![]; m.face_count()];
    for (t, f) in tris.iter().zip(&of) { own[*f as usize].push(t.map(|c| m.positions[m.corner_verts[c as usize] as usize])) }
    let halton = |mut i: usize, base: usize| {
        let (mut f, mut x) = (1.0, 0.0);
        while i > 0 { f /= base as f32; x += f * (i % base) as f32; i /= base }
        x
    };
    let seen: Vec<(f32, u64)> = own
        .par_iter()
        .enumerate()
        .with_min_len(16)
        .map(|(f, own)| {
            // places on its real triangles: the middle of a bent face lies below its surface
            let cross = |t: &[Vec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]);
            let area: f32 = own.iter().map(|t| cross(t).length()).sum();
            if area < 1e-14 {
                return (0.0, 0);
            }
            let long: f32 = own.iter().map(|t| t[0].distance(t[1]) + t[1].distance(t[2])).sum();
            let mut r = Rng::new(f as u64);
            let count = 64 + (40.0 * long / size) as usize;
            let mut places = 0u64;
            let open = (0..count).filter(|i| {
                let mut at = halton(i + 1, 5) * area;
                let t = own.iter().find(|t| { at -= cross(t).length(); at <= 0.0 }).unwrap_or(&own[0]);
                let n = cross(t).normalize_or_zero();
                let (s, q) = (halton(i + 1, 2).sqrt(), halton(i + 1, 3));
                let mid = (t[0] + t[1] + t[2]) / 3.0;
                let p = mid + (t[0].lerp(t[1].lerp(t[2], q), s) - mid) * 0.98 + n * size * 2e-5;
                let free = (0..10).any(|j| {
                    let d = if j == 0 { n } else { (vec3(r.f32() - 0.5, r.f32() - 0.5, r.f32() - 0.5).normalize_or(n) + n * 0.95).normalize_or(n) };
                    tree.ray(p, d, far).is_none()
                });
                if free && *i < 64 { places |= 1 << i }
                free
            }).count();
            (open as f32 / count as f32, places)
        })
        .collect();
    // when nothing can be seen the faces look inwards, which is another matter
    if seen.iter().all(|s| s.0 == 0.0) { vec![(1.0, u64::MAX); m.face_count()] } else { seen }
}

/// What can go, by what [`seen_where`] says: faces that nobody sees, and the crumbs between them that one look in a
/// hundred reaches through a slit. A large or an open patch stays.
pub fn unneeded(m: &Mesh, seen: &[f32]) -> Vec<bool> {
    let mut gone: Vec<bool> = seen.iter().map(|s| *s == 0.0).collect();
    if !gone.contains(&true) { return gone }
    let (patch, piece) = (crate::repair::regions(m, &gone), crate::repair::regions(m, &vec![false; m.face_count()]));
    let area: Vec<f32> = (0..m.face_count()).map(|f| m.face_normal_raw(f).length()).collect();
    let cut: std::collections::HashSet<u32> = (0..gone.len()).filter(|f| gone[*f]).map(|f| piece[f]).collect();
    let mut sums: std::collections::HashMap<u32, (f32, f32)> = Default::default();
    for f in 0..gone.len() {
        let s = sums.entry(patch[f]).or_default();
        *s = (s.0 + area[f], s.1 + area[f] * seen[f]);
    }
    let all: f32 = area.iter().sum();
    for f in 0..gone.len() {
        let (size, open) = sums[&patch[f]];
        gone[f] |= cut.contains(&piece[f]) && size < all * 1e-3 && open < size * 0.2;
    }
    gone
}

/// The smallest convex solid around points, as triangles seen from outside counter-clockwise.
/// It always comes to an end: at most ten tries with at most two faces for each point. None: flat, or no closed surface.
fn convex(p: &[DVec3]) -> Option<Vec<[usize; 3]>> {
    if let Some(f) = convex_of(p)? { return Some(f) }
    // many points nearly on one plane tear the surface: once more with every point moved by a hair
    let size = (p.iter().fold(DVec3::MIN, |a, b| a.max(*b)) - p.iter().fold(DVec3::MAX, |a, b| a.min(*b))).max_element();
    let mut r = Rng::new(7);
    (0..9).find_map(|step| {
        let by = size * 3e-5 * f64::powi(1.8, step);
        let moved: Vec<DVec3> = p.iter().map(|q| *q + dvec3(r.f32() as f64 - 0.5, r.f32() as f64 - 0.5, r.f32() as f64 - 0.5) * by).collect();
        convex_of(&moved).flatten()
    })
}
/// None: the points are flat. Some(None): rounding tore the surface open.
fn convex_of(p: &[DVec3]) -> Option<Option<Vec<[usize; 3]>>> {
    let far = |f: &dyn Fn(usize) -> f64| (0..p.len()).max_by(|a, b| f(*a).total_cmp(&f(*b)));
    let above = |t: [usize; 3], i: usize| (p[t[1]] - p[t[0]]).cross(p[t[2]] - p[t[0]]).normalize_or_zero().dot(p[i] - p[t[0]]);
    let a = 0;
    let b = far(&|i| p[i].distance(p[a]))?;
    let c = far(&|i| (p[i] - p[a]).cross(p[b] - p[a]).length())?;
    let d = far(&|i| above([a, b, c], i).abs())?;
    let eps = p[a].distance(p[b]) * 1e-6;
    let side = above([a, b, c], d);
    // thinner than a ten-thousandth of its size is flat: such a hull tears at every turn
    if side.abs() < eps * 100.0 {
        return None;
    }
    let (b, c) = if side > 0.0 { (c, b) } else { (b, c) };
    let mut faces = vec![[a, b, c], [a, d, b], [b, d, c], [c, d, a]];
    // the outermost first, then points along the sides are left out
    let mid = p.iter().sum::<DVec3>() / p.len() as f64;
    let mut rest: Vec<usize> = (0..p.len()).filter(|i| ![a, b, c, d].contains(i)).collect();
    rest.sort_by(|x, y| p[*y].distance_squared(mid).total_cmp(&p[*x].distance_squared(mid)).then(x.cmp(y)));
    for i in rest {
        let (lit, dark): (Vec<[usize; 3]>, Vec<_>) = faces.iter().partition(|t| above(**t, i) > eps);
        if lit.is_empty() {
            continue;
        }
        let sides: std::collections::HashSet<(usize, usize)> = lit.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).collect();
        faces = dark;
        for t in &lit {
            for (x, y) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                if !sides.contains(&(y, x)) {
                    faces.push([x, y, i]);
                }
            }
        }
        // a closed surface never has more
        if faces.len() > 2 * p.len() { return Some(None) }
    }
    let mut edges = std::collections::HashSet::new();
    let once = faces.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).all(|e| edges.insert(e));
    Some((once && edges.iter().all(|(a, b)| edges.contains(&(*b, *a)))).then_some(faces))
}
/// The box around points; what is flat gets a hundredth of its size as thickness.
pub fn boxed(points: &[Vec3]) -> Vec<Vec3> {
    let b = Aabb::from_points(points);
    let half = (b.size() / 2.0).max(Vec3::splat((b.size().max_element() / 200.0).max(1e-4)));
    (0..8).map(|i| b.center() + half * vec3([-1.0, 1.0][i & 1], [-1.0, 1.0][i >> 1 & 1], [-1.0, 1.0][i >> 2])).collect()
}
/// The same as a mesh.
pub fn hull(points: &[Vec3]) -> Option<Mesh> {
    let points = &outermost(points, 400)[..];
    let faces = convex(&points.iter().map(|p| p.as_dvec3()).collect::<Vec<_>>())?;
    let used: Vec<usize> = faces.iter().flatten().copied().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    let faces: Vec<Vec<u32>> = faces.iter().map(|t| t.iter().map(|i| used.binary_search(i).unwrap() as u32).collect()).collect();
    Mesh::from_polygons(used.iter().map(|i| points[*i]).collect(), &faces, &[]).ok()
}
/// A convex solid with its sides as planes (normal, distance).
#[derive(Clone)]
struct Lump {
    points: Vec<Vec3>,
    sides: Vec<Vec4>,
    volume: f32,
    /// places of the grid that lie in it and are empty
    air: usize,
}
impl Lump {
    fn new(points: &[Vec3], grid: &[(Vec3, bool)]) -> Option<Lump> {
        let p: Vec<DVec3> = points.iter().map(|p| p.as_dvec3()).collect();
        let faces = convex(&p)?;
        let mid = p.iter().sum::<DVec3>() / p.len() as f64;
        let volume = faces.iter().map(|t| (p[t[0]] - mid).dot((p[t[1]] - mid).cross(p[t[2]] - mid))).sum::<f64>() / 6.0;
        let sides = faces.iter().filter_map(|t| { let n = (p[t[1]] - p[t[0]]).cross(p[t[2]] - p[t[0]]).try_normalize()?; Some(n.extend(n.dot(p[t[0]])).as_vec4()) }).collect();
        let used: std::collections::BTreeSet<usize> = faces.iter().flatten().copied().collect();
        let mut l = Lump { points: used.iter().map(|i| points[*i]).collect(), sides, volume: volume as f32, air: 0 };
        let b = Aabb::from_points(&l.points);
        l.air = grid.iter().filter(|(q, full)| !full && b.contains(*q) && l.holds(*q)).count();
        Some(l)
    }
    fn holds(&self, q: Vec3) -> bool {
        self.sides.iter().all(|s| s.truncate().dot(q) <= s.w)
    }
}
/// A few convex solids (at most `most`) around a thing made of pieces, for things to bump into:
/// one when nearly everything in it is solid or closed off, otherwise as many as its shape asks for.
/// True: no solid could be found around it (it may be flat), so it is the box.
pub fn solids(pieces: &[Vec<Vec3>], most: usize) -> (Vec<Vec<Vec3>>, bool) {
    if pieces.iter().all(|p| p.is_empty()) { return (vec![], false) }
    // a sculpted piece has thousands of points: its outline needs only those that stick out furthest
    let pieces: Vec<Vec<Vec3>> = pieces.par_iter().map(|p| outermost(p, 260)).collect();
    let pieces = &pieces[..];
    let all: Vec<Vec3> = pieces.iter().flatten().copied().collect();
    let b = Aabb::from_points(&all);
    let step = (b.size().max_element() / 26.0).max(1e-5);
    let n = (b.size() / step).ceil().as_uvec3() + 2;
    let at = |i: u32| b.min + (uvec3(i % n.x, i / n.x % n.y, i / n.x / n.y).as_vec3() - 0.5) * step;
    let count = n.x * n.y * n.z;
    // a thing thinner than the grid: every piece is a little thicker for the count
    let parts: Vec<Lump> = pieces.par_iter().filter_map(|p| Lump::new(p, &[])).collect();
    let mut full: Vec<bool> = (0..count).into_par_iter().map(|i| parts.iter().any(|l| l.sides.iter().all(|s| s.truncate().dot(at(i)) <= s.w + step * 0.5))).collect();
    // what the outside cannot reach is full as well
    let mut open = vec![false; count as usize];
    let mut todo: Vec<u32> = (0..count).filter(|i| { let c = uvec3(i % n.x, i / n.x % n.y, i / n.x / n.y); !full[*i as usize] && (c.cmpeq(UVec3::ZERO).any() || c.cmpeq(n - 1).any()) }).collect();
    todo.iter().for_each(|i| open[*i as usize] = true);
    while let Some(i) = todo.pop() {
        let c = uvec3(i % n.x, i / n.x % n.y, i / n.x / n.y);
        for (k, by) in [(0, 1), (1, n.x), (2, n.x * n.y)] {
            for (ok, j) in [(c[k] > 0, i.wrapping_sub(by)), (c[k] + 1 < n[k], i + by)] {
                if ok && !open[j as usize] && !full[j as usize] {
                    open[j as usize] = true;
                    todo.push(j);
                }
            }
        }
    }
    full.iter_mut().zip(&open).for_each(|(f, o)| *f |= !o);
    let grid: Vec<(Vec3, bool)> = (0..count).map(|i| (at(i), full[i as usize])).collect();
    let Some(one) = Lump::new(&all, &grid) else { return (vec![boxed(&all)], true) };
    let inside = (one.volume / step.powi(3)).max(1.0);
    if (one.air as f32) < inside * 0.3 || most <= 1 {
        return (vec![one.points], false);
    }
    let mut lumps: Vec<Lump> = parts.iter().filter_map(|l| Lump::new(&l.points, &grid)).collect();
    // join the two that take in the least air, as long as that is little or there are too many
    let join = |a: &Lump, b: &Lump| Lump::new(&a.points.iter().chain(&b.points).copied().collect::<Vec<_>>(), &grid).map(|l| (l.air as f32 + l.volume / step.powi(3) * 0.01, l));
    let mut pairs: Vec<Vec<Option<f32>>> = (0..lumps.len()).into_par_iter().map(|i| (0..i).map(|j| join(&lumps[i], &lumps[j]).map(|x| x.0)).collect()).collect();
    while lumps.len() > 1 {
        let best = pairs.iter().enumerate().flat_map(|(i, r)| r.iter().enumerate().filter_map(move |(j, c)| c.map(|c| (c, i, j)))).min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((cost, i, j)) = best else { break };
        if lumps.len() <= most && cost > inside * 0.04 {
            break;
        }
        let Some((_, l)) = join(&lumps[i], &lumps[j]) else { break };
        lumps.remove(i);
        pairs.remove(i);
        pairs.iter_mut().skip(i).for_each(|r| { r.remove(i); });
        lumps[j] = l;
        let new: Vec<Option<f32>> = (0..lumps.len()).into_par_iter().map(|k| if k == j { None } else { join(&lumps[j], &lumps[k]).map(|x| x.0) }).collect();
        for (k, c) in new.into_iter().enumerate() {
            if k < j { pairs[j][k] = c } else if k > j { pairs[k][j] = c }
        }
    }
    if lumps.is_empty() { return (vec![one.points], false) }
    (lumps.into_iter().map(|l| l.points).collect(), false)
}

/// The points that lie furthest out in `ways` directions; short lists stay as they are.
fn outermost(points: &[Vec3], ways: usize) -> Vec<Vec3> {
    if points.len() <= ways * 2 { return points.to_vec() }
    let mut keep: Vec<usize> = (0..ways).map(|i| {
        let z = 1.0 - (2.0 * i as f32 + 1.0) / ways as f32;
        let (a, flat) = (i as f32 * 2.399_963, (1.0 - z * z).sqrt());
        let d = vec3(a.cos() * flat, a.sin() * flat, z);
        (0..points.len()).max_by(|a, b| points[*a].dot(d).total_cmp(&points[*b].dot(d))).unwrap_or(0)
    }).collect();
    keep.sort_unstable();
    keep.dedup();
    keep.into_iter().map(|i| points[i]).collect()
}
/// Hard edges that stick out, to be shown round in a normal map.
#[derive(Debug)]
pub struct Rims {
    cell: f32,
    map: std::collections::HashMap<[i32; 3], Vec<u32>>,
    /// ends, normals of the two faces, group, radius
    list: Vec<([Vec3; 2], [Vec3; 2], u32, f32)>,
}
impl Rims {
    /// `reach`: the largest radius that will be asked for.
    pub fn new(reach: f32) -> Rims {
        Rims { cell: reach.max(1e-6) * 2.0, map: Default::default(), list: vec![] }
    }
    /// The edges of a mesh; `group` keeps the ones of different pieces apart.
    pub fn add(&mut self, m: &Mesh, place: Affine3A, group: u32, angle: f32, radius: f32) {
        let t = Topo::new(m);
        let hard = hard_edges(&t, angle);
        for e in 0..m.edge_count() as u32 {
            let f: Vec<u32> = t.edge_faces(e).collect();
            let (true, [a, b]) = (hard[e as usize], &f[..]) else { continue };
            let turn = place.matrix3.inverse().transpose();
            let n = [*a, *b].map(|f| (turn * m.face_normal_raw(f as usize)).normalize_or_zero());
            if n[0].dot(n[1]) > 0.985 {
                continue;
            }
            let p = m.edges[e as usize].map(|v| place.transform_point3(m.positions[v as usize]));
            // sticks out when the other face lies behind this one
            let c = [*a, *b].map(|f| place.transform_point3(m.face_center(f as usize)));
            if (c[1] - p[0]).dot(n[0]) > 0.0 {
                continue;
            }
            let i = self.list.len() as u32;
            self.list.push((p, n, group, radius));
            let steps = (p[0].distance(p[1]) / self.cell * 2.0).ceil().max(1.0) as usize;
            let mut last = None;
            for s in 0..=steps {
                let q = self.key(p[0].lerp(p[1], s as f32 / steps as f32));
                if last != Some(q) {
                    self.map.entry(q).or_default().push(i);
                    last = Some(q);
                }
            }
        }
    }
    fn key(&self, p: Vec3) -> [i32; 3] {
        (p / self.cell).floor().as_ivec3().to_array()
    }
    /// The normal at a place as if all hard edges near it were round.
    pub fn round(&self, p: Vec3, n: Vec3, group: u32) -> Vec3 {
        let k = self.key(p);
        let mut add = Vec3::ZERO;
        let mut seen: [u32; 32] = [NONE; 32];
        let mut many = 0;
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let Some(l) = self.map.get(&[k[0] + x, k[1] + y, k[2] + z]) else { continue };
                    for i in l {
                        if seen[..many].contains(i) {
                            continue;
                        }
                        if many < seen.len() {
                            seen[many] = *i;
                            many += 1;
                        }
                        let (e, m, g, radius) = &self.list[*i as usize];
                        // of the two faces one is ours
                        let (own, other) = if m[0].dot(n) > m[1].dot(n) { (m[0], m[1]) } else { (m[1], m[0]) };
                        if *g != group || own.dot(n) < 0.8 {
                            continue;
                        }
                        let d = e[1] - e[0];
                        let q = e[0] + d * ((p - e[0]).dot(d) / d.length_squared().max(1e-20)).clamp(0.0, 1.0);
                        if (p - q).dot(own).abs() > *radius {
                            continue;
                        }
                        let near = 1.0 - (p - q).length() / *radius;
                        if near > 0.0 {
                            add += other * (near * near * (3.0 - 2.0 * near));
                        }
                    }
                }
            }
        }
        (n + add).normalize_or(n)
    }
}

/// The triangles that are left when flat pieces narrower than `width` metres are left out. The points stay, so
/// that a game can switch between both: from where `width` is less than a pixel nobody sees the difference.
pub fn without_slivers(m: &RenderMesh, width: f32) -> Vec<[u32; 3]> {
    let normal = |t: &[u32; 3]| { let [a, b, c] = t.map(|i| m.positions[i as usize]); (b - a).cross(c - a) };
    let normals: Vec<Vec3> = m.indices.iter().map(normal).collect();
    let mut group: Vec<usize> = (0..m.indices.len()).collect();
    fn top(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i { g[i] = g[g[i]]; i = g[i] }
        i
    }
    let mut sides: std::collections::HashMap<(u32, u32), usize> = Default::default();
    for (i, t) in m.indices.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let Some(j) = sides.insert((a.min(b), a.max(b)), i) else { continue };
            if normals[i].normalize_or_zero().dot(normals[j].normalize_or_zero()) > 0.985 {
                let (x, y) = (top(&mut group, i), top(&mut group, j));
                group[x] = y;
            }
        }
    }
    let mut flat: std::collections::HashMap<usize, (f32, Vec<Vec3>)> = Default::default();
    for (i, t) in m.indices.iter().enumerate() {
        let f = flat.entry(top(&mut group, i)).or_default();
        f.0 += normals[i].length() * 0.5;
        f.1.extend(t.map(|v| m.positions[v as usize]));
    }
    let wide: std::collections::HashSet<usize> = flat.into_iter().filter(|(_, (area, points))| {
        let far = |from: Vec3| points.iter().copied().max_by(|a, b| a.distance_squared(from).total_cmp(&b.distance_squared(from))).unwrap();
        let end = far(points[0]);
        *area >= width * end.distance(far(end))
    }).map(|f| f.0).collect();
    (0..m.indices.len()).filter(|i| wide.contains(&top(&mut group, *i))).map(|i| m.indices[i]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(size: Vec3, at: Vec3) -> Mesh {
        let mut m = Primitive::Cube { size: 2.0 }.build();
        m.positions.make_mut().iter_mut().for_each(|p| *p = *p * 0.5 * size + at);
        m.touch();
        m
    }
    #[test]
    fn covered_faces_go() {
        let (a, b) = (block(Vec3::ONE, Vec3::ZERO), block(vec3(0.4, 0.4, 0.6), vec3(0.0, 0.0, 0.7)));
        let both = crate::join::join(&[&a, &b].map(|m| crate::join::Part { mesh: m, transform: Affine3A::IDENTITY, materials: None }));
        let (m, n) = drop_covered(&both);
        // the foot of the small block is inside the big one, everything else shows
        assert_eq!((n, m.face_count()), (1, 11));
        m.validate().unwrap();
    }
    #[test]
    fn crumbs_between_unseen_faces_go() {
        let m = Primitive::Grid { size: 1.0, x_subdivisions: 40, y_subdivisions: 40 }.build();
        let mid = 20 * 40 + 20;
        let left = |all: f32, one: f32| { let mut s = vec![all; m.face_count()]; s[mid] = one; unneeded(&m, &s).iter().filter(|g| !**g).count() };
        assert_eq!((left(0.0, 0.05), left(0.0, 0.5), left(0.05, 0.0), left(0.05, 0.05)), (0, 1, 1599, 1600));
    }
    #[test]
    fn floating_pieces_are_found() {
        let l = [block(Vec3::ONE, Vec3::ZERO), block(vec3(0.1, 0.1, 3.0), Vec3::ZERO), block(vec3(1.0, 1.0, 0.1), vec3(0.0, 0.0, 1.55)), block(vec3(0.2, 0.2, 0.2), vec3(1.0, 0.0, 0.0))];
        // a rod right through the block, a plate on its end, and one that hangs in the air
        assert_eq!(touching(&l, 0.001), [0, 0, 0, 1]);
        assert_eq!(touching(&l, 0.45), [0, 0, 0, 0]);
    }
    #[test]
    fn twisted_faces_stay() {
        // a column that turns by 30 degrees: its sides are bent
        let ring = |z: f32, a: f32| (0..4).map(move |i| { let p = Vec2::from_angle((i as f32 * 90.0 + a).to_radians()); vec3(p.x, p.y, z) });
        let points: Vec<Vec3> = ring(0.0, 0.0).chain(ring(1.0, 30.0)).chain(ring(2.0, 0.0)).collect();
        let mut faces: Vec<Vec<u32>> = vec![vec![3, 2, 1, 0], vec![8, 9, 10, 11]];
        for r in [0, 4] { for i in 0..4 { let j = (i + 1) % 4; faces.push(vec![r + i, r + j, r + 4 + j, r + 4 + i]) } }
        let m = Mesh::from_polygons(points, &faces, &[]).unwrap();
        assert!(covered(&m).iter().all(|c| !c));
    }
    #[test]
    fn mostly_hidden_faces_get_fewer_pixels() {
        // a plate with two tiles on it that leave a gap of a tenth
        let list = [block(vec3(2.0, 2.0, 0.2), Vec3::ZERO), block(vec3(0.9, 2.0, 0.1), vec3(-0.55, 0.0, 0.15)), block(vec3(0.9, 2.0, 0.1), vec3(0.55, 0.0, 0.15))];
        let m = crate::join::join(&list.iter().map(|m| crate::join::Part { mesh: m, transform: Affine3A::IDENTITY, materials: None }).collect::<Vec<_>>());
        let seen = seen(&m);
        let up: Vec<usize> = (0..m.face_count()).filter(|f| m.face_normal_raw(*f).normalize().z > 0.9).collect();
        let (plate, tile) = (*up.iter().min_by(|a, b| m.face_center(**a).z.total_cmp(&m.face_center(**b).z)).unwrap(), *up.iter().max_by(|a, b| m.face_center(**a).z.total_cmp(&m.face_center(**b).z)).unwrap());
        assert!(seen[plate] > 0.0 && seen[plate] < 0.35, "{}", seen[plate]);
        assert_eq!(seen[tile], 1.0);
        let t = Topo::new(&m);
        let mut uv = vec![Vec2::ZERO; m.corner_count()];
        crate::uv::project_smart(&t, &mut uv, None, 60f32.to_radians(), Vec3::ONE);
        let wide = |uv: &[Vec2], f: usize| { let r = m.face_range(f); (r.start + 1..r.end).map(|c| uv[c].distance(uv[c - 1])).fold(0.0, f32::max) };
        let before = (wide(&uv, plate), wide(&uv, tile));
        shrink_hidden(&t, &mut uv, &seen, &vec![1.0; m.face_count()]);
        assert!(wide(&uv, plate) < before.0 * 0.8);
        assert_eq!(wide(&uv, tile), before.1);
    }
    #[test]
    fn big_faces_decide() {
        let mut m = Primitive::RoundedBox { size: vec3(1.0, 1.0, 1.0), radius: 0.02, segments: 1 }.build();
        weigh_normals(&mut m, 60f32.to_radians());
        let t = Topo::new(&m);
        for f in 0..m.face_count() {
            let raw = m.face_normal_raw(f);
            if raw.length() > 1.0 {
                assert!(m.face_range(f).all(|c| m.corner_normals[c].dot(raw.normalize()) > 0.998), "a side bends by {}", m.face_range(f).map(|c| m.corner_normals[c].dot(raw.normalize())).fold(1.0, f32::min));
            }
        }
        drop(t);
        m.validate().unwrap();
    }
    #[test]
    fn hard_edges_turn_round() {
        let m = block(Vec3::ONE, Vec3::ZERO);
        let mut r = Rims::new(0.05);
        r.add(&m, Affine3A::IDENTITY, 0, 0.6, 0.05);
        assert_eq!(r.list.len(), 12);
        let at = |x: f32| r.round(vec3(x, 0.0, 0.5), Vec3::Z, 0);
        assert!(at(0.0) == Vec3::Z && at(0.44) == Vec3::Z);
        // on the edge both sides agree
        assert!(at(0.5).abs_diff_eq(vec3(1.0, 0.0, 1.0).normalize(), 1e-4), "{:?}", at(0.5));
        assert!(r.round(vec3(0.5, 0.0, 0.5), Vec3::X, 0).abs_diff_eq(at(0.5), 1e-4));
        assert_eq!(r.round(vec3(0.5, 0.0, 0.5), Vec3::Z, 1), Vec3::Z);
    }
    #[test]
    fn few_solids() {
        let cube = |a: Vec3, b: Vec3| (0..8).map(|i| a.lerp(b, 0.0) + (b - a) * vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32)).collect::<Vec<_>>();
        // a closed box of six boards is one solid
        let (o, i) = (1.0, 0.9);
        let shut = [cube(vec3(-o, -o, -o), vec3(-i, o, o)), cube(vec3(i, -o, -o), vec3(o, o, o)), cube(vec3(-o, -o, -o), vec3(o, -i, o)), cube(vec3(-o, i, -o), vec3(o, o, o)), cube(vec3(-o, -o, -o), vec3(o, o, -i)), cube(vec3(-o, -o, i), vec3(o, o, o))];
        let s = solids(&shut, 8).0;
        assert_eq!((s.len(), s[0].len()), (1, 8));
        // a table is a top and four legs, or two pairs of them, but not a block
        let leg = |x: f32, y: f32| cube(vec3(x, y, 0.0), vec3(x + 0.08, y + 0.08, 0.7));
        let table = [cube(vec3(-0.8, -0.5, 0.7), vec3(0.8, 0.5, 0.75)), leg(-0.75, -0.45), leg(0.67, -0.45), leg(-0.75, 0.37), leg(0.67, 0.37)];
        assert!((3..=5).contains(&solids(&table, 8).0.len()));
        assert!(solids(&table, 2).0.len() <= 2);
    }
    /// Nothing here may run for ever: the answer of `f`, or a failed test after 20 seconds.
    fn soon<T: Send + 'static>(what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tell, hear) = std::sync::mpsc::channel();
        std::thread::spawn(move || drop(tell.send(f())));
        hear.recv_timeout(std::time::Duration::from_secs(20)).unwrap_or_else(|_| panic!("{what} takes too long or fails"))
    }
    /// The hull of points is closed and as large as they are.
    fn fits(what: &str, points: Vec<Vec3>) {
        let size = Aabb::from_points(&points).size();
        let m = soon(what, move || hull(&points)).unwrap_or_else(|| panic!("{what}: no hull"));
        m.validate().unwrap();
        assert_eq!(m.face_count(), 2 * m.positions.len() - 4, "{what} is not closed");
        let off = (Aabb::from_points(&m.positions).size() - size).abs().max_element();
        assert!(off < size.max_element() * 0.02, "{what}: {off} off");
    }
    #[test]
    fn any_points_get_a_shape() {
        for seed in 0..40 {
            let mut r = Rng::new(seed);
            // flat only up to rounding, as a sculpted underside is
            let rough = [0.0, 1e-7, 1e-6, 1e-5][seed as usize % 4];
            let lump = (0..300).map(|_| { let d = r.unit_vec3() * r.range(0.9, 1.0); let floor = -0.3 + rough * (r.f32() - 0.5); vec3(d.x, d.y * 0.8, d.z.max(floor)) }).collect();
            fits("a lump that stands", lump);
            fits("a ball", (0..[300, 5000][seed as usize % 2]).map(|_| r.unit_vec3()).collect());
            // a plate has no hull: it gets a thin box, and says so
            let plate: Vec<Vec3> = (0..300).map(|_| vec3(r.f32(), r.f32() * 0.6, rough * r.f32())).collect();
            let size = Aabb::from_points(&plate).size();
            let (list, plain) = soon("a plate", move || solids(&[plate], 4));
            assert_eq!(list.len(), 1);
            let own = Aabb::from_points(&list[0]).size();
            assert!((own - size).abs().max_element() < 0.02, "{own} {size}");
            assert!(plain, "nobody hears that it is a box");
            assert!(hull(&list[0]).is_some());
        }
        assert!(solids(&[], 4).0.is_empty());
    }
    #[test]
    fn a_whole_house_gets_shapes() {
        // the recipe "House": walls, roofs, boards and panes, most of their points in a few planes. One line is one piece
        let pieces: Vec<Vec<Vec3>> = include_str!("house_points.txt").lines().map(|l| l.split(' ').map(|p| { let n: Vec<f32> = p.split(',').map(|v| v.parse().unwrap()).collect(); vec3(n[0], n[1], n[2]) }).collect()).collect();
        let size = Aabb::from_points(pieces.iter().flatten()).size();
        let (list, plain) = soon("a house", move || solids(&pieces, 4));
        assert!(!plain && (1..=4).contains(&list.len()), "{plain} {}", list.len());
        assert!((Aabb::from_points(list.iter().flatten()).size() - size).abs().max_element() < 0.05);
        for l in &list { hull(l).unwrap().validate().unwrap() }
    }
    #[test]
    fn a_fine_piece_needs_few_points() {
        // 20,000 points of an egg, some of them on one plane
        let egg: Vec<Vec3> = (0..20_000).map(|i| { let z = 1.0 - (2.0 * i as f32 + 1.0) / 20_000.0; let (a, f) = (i as f32 * 2.399_963, (1.0 - z * z).sqrt()); vec3(a.cos() * f, a.sin() * f * 0.7, (z * 0.6).max(-0.3)) }).collect();
        let s = solids(std::slice::from_ref(&egg), 4).0;
        assert_eq!(s.len(), 1);
        let (a, b) = (Aabb::from_points(&s[0]).size(), Aabb::from_points(&egg).size());
        assert!((a - b).abs().max_element() < 0.03, "{a} {b}");
    }
    #[test]
    fn slivers_go_first() {
        // a board of 1 x 0.2 x 0.03: far away only its two wide sides are left
        let r = RenderMesh::from_mesh(&block(vec3(1.0, 0.2, 0.03), Vec3::ZERO));
        assert_eq!([0.02, 0.1, 0.5].map(|w| without_slivers(&r, w).len()), [12, 4, 0]);
    }
}
