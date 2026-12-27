//! Making a found mesh usable: what scanners, generators and careless exports leave behind.

use crate::{bvh::MeshBvh, edit::*, topo::*};
use genga_core::*;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct Repair {
    /// loose pieces smaller than this part of the whole mesh go away; 0 = none
    pub crumbs: f32,
    /// pull in needles
    pub spikes: bool,
    /// close holes with up to this many edges; 0 = all
    pub holes: Option<usize>,
}
impl Default for Repair {
    fn default() -> Self {
        Repair { crumbs: 0.02, spikes: true, holes: Some(0) }
    }
}
/// How much [`repair`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct Repaired {
    pub merged_verts: usize,
    pub loose_verts: usize,
    pub loose_edges: usize,
    pub bad_points: usize,
    pub degenerate_faces: usize,
    pub double_faces: usize,
    /// edges with more than two faces that were taken apart
    pub crowded_edges: usize,
    pub crumbs: usize,
    pub spikes: usize,
    pub filled_holes: usize,
    pub flipped_faces: usize,
}

pub fn repair(m: &Mesh, o: &Repair) -> (Mesh, Repaired) {
    let mut r = Repaired::default();
    let mut m = m.clone();
    m.primitive = None;
    let bad: Vec<u32> = (0..m.vert_count() as u32).filter(|v| !m.positions[*v as usize].is_finite()).collect();
    if !bad.is_empty() {
        r.bad_points = bad.len();
        m = delete(&m, Delete::Verts, &bad).mesh;
    }
    let size = m.bounds().size().length();
    if m.face_count() == 0 || !(size > 0.0) {
        return (m, r);
    }
    let clean = |m: &Mesh, doubles: Option<f32>, normals: bool, r: &mut Repaired| {
        let (m, c) = cleanup(m, &Cleanup { doubles, loose: true, degenerate: true, holes: None, normals });
        r.merged_verts += c.merged_verts;
        r.loose_verts += c.loose_verts;
        r.loose_edges += c.loose_edges;
        r.degenerate_faces += c.degenerate_faces;
        r.flipped_faces += c.flipped_faces;
        m
    };
    m = clean(&m, Some(size * 1e-6), false, &mut r);
    let twice = doubles(&m);
    if !twice.is_empty() {
        r.double_faces = twice.len();
        m = delete(&m, Delete::OnlyFaces, &twice).mesh;
    }
    if o.crumbs > 0.0 {
        let (new, n) = drop_crumbs(&m, o.crumbs);
        (m, r.crumbs) = (new, n);
    }
    let t = Topo::new(&m);
    let crowded: Vec<u32> = (0..m.edge_count() as u32).filter(|e| t.edge_valence(*e) > 2).collect();
    if !crowded.is_empty() {
        r.crowded_edges = crowded.len();
        m = split_edges(&m, &crowded).mesh;
        // taking walls apart leaves scraps
        let (new, n) = drop_crumbs(&m, o.crumbs.min(0.02));
        m = new;
        r.crumbs += n;
    }
    if o.spikes {
        let (new, n) = pull_spikes(&m);
        (m, r.spikes) = (new, n);
    }
    if let Some(sides) = o.holes {
        let (e, n) = fill_holes(&m, None, sides);
        (m, r.filled_holes) = (e.mesh, n);
    }
    m = clean(&m, None, true, &mut r);
    (m, r)
}

/// Faces that lie on a face with the same corners.
fn doubles(m: &Mesh) -> Vec<u32> {
    let mut seen = HashSet::with_capacity(m.face_count());
    (0..m.face_count() as u32)
        .filter(|f| {
            let mut k = m.face_verts(*f as usize).to_vec();
            k.sort_unstable();
            !seen.insert(k)
        })
        .collect()
}

/// Remove loose pieces whose box is smaller than `share` of the box of everything. The biggest piece stays.
pub fn drop_crumbs(m: &Mesh, share: f32) -> (Mesh, usize) {
    let (part, n) = vert_islands(m);
    if n < 2 {
        return (m.clone(), 0);
    }
    let mut boxes = vec![Aabb::EMPTY; n];
    part.iter().zip(&m.positions).for_each(|(p, v)| boxes[*p as usize].add(*v));
    let sizes: Vec<f32> = boxes.iter().map(|b| b.size().length()).collect();
    let (whole, most) = (m.bounds().size().length(), sizes.iter().copied().fold(0.0, f32::max));
    let small: Vec<bool> = sizes.iter().map(|s| *s < whole * share && *s < most).collect();
    let count = small.iter().filter(|s| **s).count();
    if count == 0 {
        return (m.clone(), 0);
    }
    let verts: Vec<u32> = (0..m.vert_count() as u32).filter(|v| small[part[*v as usize] as usize]).collect();
    (delete(m, Delete::Verts, &verts).mesh, count)
}

/// Faces that nobody can see from outside, however one looks: things locked in, and the inner wall that models from
/// generators have close behind their skin. What stays is a rim at openings (sleeve, mouth, hood), small dark places
/// like the ground of a fold, and sheets that are seen from behind only.
pub fn unseen(m: &Mesh) -> Vec<bool> {
    let n = m.face_count();
    let bounds = m.bounds();
    let size = bounds.size().length();
    if n == 0 || !(size > 0.0) || !size.is_finite() {
        return vec![false; n];
    }
    let (tree, far) = (MeshBvh::new(m), size * 2.0);
    let normal: Vec<Vec3> = (0..n).map(|f| m.face_normal_raw(f)).collect();
    let mut hidden: Vec<bool> = (0..n)
        .into_par_iter()
        .with_min_len(64)
        .map(|f| {
            let face = normal[f].normalize_or(Vec3::Z);
            let (middle, corners) = (m.face_center(f), m.face_verts(f));
            let mut r = Rng::new(f as u64);
            let mut free = |side: f32, i: usize| {
                let at = if i % 3 == 0 { middle } else { middle.lerp(m.positions[corners[i % corners.len()] as usize], 0.6) };
                let n = face * side;
                let d = if i == 0 { n } else { (vec3(r.f32() - 0.5, r.f32() - 0.5, r.f32() - 0.5) * 2.0 + n * 0.8).normalize_or(n) };
                d.dot(n) > 0.05 && tree.ray(at + n * size * 4e-6, d, far).is_none()
            };
            // a wall that pokes through the skin shows its back here and there, a sheet turned the wrong way everywhere
            !(0..40).any(|i| free(1.0, i)) && (0..16).filter(|i| free(-1.0, *i)).count() < 6
        })
        .collect();
    // the other way round: what is met by looks from all sides stays, so that no hole comes up
    let side = 72;
    let met: Vec<(u32, Vec3, Vec3)> = (0..64 * side * side)
        .into_par_iter()
        .with_min_len(256)
        .filter_map(|i| {
            let (k, x, y) = (i / (side * side), i % side, i / side % side);
            let z = 1.0 - (k as f32 + 0.5) / 32.0;
            let (s, c) = (k as f32 * 2.399_963).sin_cos();
            let d = vec3(c * (1.0 - z * z).sqrt(), s * (1.0 - z * z).sqrt(), z);
            let u = d.any_orthonormal_vector();
            let q = (vec2(x as f32, y as f32) + 0.5) / side as f32 - 0.5;
            let hit = tree.ray(bounds.center() + (u * q.x + d.cross(u) * q.y) * size - d * size, d, far)?;
            (normal[hit.face as usize].dot(d) < 0.0).then_some((hit.face, hit.position, d))
        })
        .collect();
    met.iter().for_each(|h| hidden[h.0 as usize] = false);
    // what a face shows when it speaks or looks around: a room behind lips, teeth, the back of an eye
    let mut moves = vec![false; m.vert_count()];
    for k in &m.shape_keys {
        moves.iter_mut().zip(k.positions.iter().zip(m.positions.iter())).for_each(|(o, (a, b))| *o |= a.distance(*b) > size * 1e-5);
    }
    let eye: Vec<bool> = m.vertex_groups.iter().map(|g| matches!(g.as_str(), "LeftEye" | "RightEye")).collect();
    if eye.contains(&true) {
        moves.iter_mut().enumerate().for_each(|(v, o)| *o |= m.deform.of(v).iter().any(|w| w.weight > 0.5 && eye.get(w.group as usize) == Some(&true)));
    }
    (0..n).filter(|f| m.face_verts(*f).iter().any(|v| moves[*v as usize])).for_each(|f| hidden[f] = false);

    let area = |f: usize| normal[f].length();
    let small = 0.004 * (0..n).map(area).sum::<f32>();
    let sizes = |group: &[u32]| { let mut sum: HashMap<u32, f32> = HashMap::new(); (0..n).for_each(|f| *sum.entry(group[f]).or_default() += area(f)); sum };
    // where a hidden wall comes through the skin by a hair's breadth the skin is right behind it. The wall around such
    // a spot is much larger than the spot; a button or an ear ring that lies on the skin hides only its own back
    let group = regions(m, &hidden);
    let sum = sizes(&group);
    let mut beside: HashSet<(u32, u32)> = HashSet::new();
    let mut first = vec![u32::MAX; m.edges.len()];
    for f in 0..n {
        for c in m.face_range(f) {
            let e = m.corner_edges[c] as usize;
            let o = if first[e] == u32::MAX { first[e] = f as u32; continue } else { first[e] as usize };
            if hidden[f] != hidden[o] {
                beside.insert(if hidden[f] { (group[o], group[f]) } else { (group[f], group[o]) });
            }
        }
    }
    let mut wall: HashMap<u32, f32> = HashMap::new();
    beside.iter().for_each(|(spot, w)| *wall.entry(*spot).or_default() += sum[w]);
    let through = |f: usize| !hidden[f] && sum[&group[f]] < small && wall.get(&group[f]).is_some_and(|w| *w > 4.0 * sum[&group[f]]);
    let mut looks: HashMap<u32, (usize, usize)> = HashMap::new();
    for (f, p, d) in met.iter().filter(|h| through(h.0 as usize)) {
        let (mut at, mut left, mut skin) = (*p, size * 0.005, false);
        while let Some(h) = tree.ray(at + *d * size * 4e-6, *d, left) {
            let o = h.face as usize;
            skin = normal[o].dot(*d) < 0.0 && !hidden[o] && sum[&group[o]] >= small;
            left -= h.distance + size * 4e-6;
            at = h.position;
            if skin || left <= 0.0 {
                break;
            }
        }
        let c = looks.entry(group[*f as usize]).or_default();
        *c = (c.0 + skin as usize, c.1 + 1);
    }
    let spot: Vec<usize> = (0..n).filter(|f| through(*f) && looks.get(&group[*f]).is_some_and(|c| c.0 * 20 >= c.1 * 19)).collect();
    spot.iter().for_each(|f| hidden[*f] = true);

    // other small places in what is seen stay
    let (part, parts) = vert_islands(m);
    let own = |f: usize| part[m.face_verts(f)[0] as usize] as usize;
    let mut locked = vec![true; parts];
    (0..n).filter(|f| !hidden[*f]).for_each(|f| locked[own(f)] = false);
    let group = regions(m, &hidden);
    let sum = sizes(&group);
    let walls: HashSet<u32> = spot.iter().map(|f| group[*f]).collect();
    (0..n).for_each(|f| hidden[f] = hidden[f] && (locked[own(f)] || sum[&group[f]] > small || walls.contains(&group[f])));
    // and the rim: some way inwards from what is seen
    let rim = size * 0.015;
    let mut way = vec![f32::MAX; m.vert_count()];
    (0..n).filter(|f| !hidden[*f]).for_each(|f| m.face_verts(f).iter().for_each(|v| way[*v as usize] = 0.0));
    let near: Vec<([u32; 2], f32)> = m.edges.iter().map(|e| (*e, m.positions[e[0] as usize].distance(m.positions[e[1] as usize]))).filter(|e| e.1 < rim).collect();
    for _ in 0..200 {
        let mut more = false;
        for ([a, b], l) in &near {
            let (a, b) = (*a as usize, *b as usize);
            let (x, y) = (way[a].min(way[b] + l), way[b].min(way[a] + l));
            more |= (x < way[a] && x < rim) || (y < way[b] && y < rim);
            (way[a], way[b]) = (x, y);
        }
        if !more {
            break;
        }
    }
    (0..n).for_each(|f| hidden[f] = hidden[f] && !m.face_verts(f).iter().all(|v| way[*v as usize] < rim));
    hidden
}
/// A number for every face: the same for faces that share an edge and are marked alike.
pub(crate) fn regions(m: &Mesh, mark: &[bool]) -> Vec<u32> {
    let mut g = Union::new(m.face_count());
    let mut first: HashMap<(u32, bool), u32> = HashMap::new();
    for f in 0..m.face_count() {
        for c in m.face_range(f) {
            let o = *first.entry((m.corner_edges[c], mark[f])).or_insert(f as u32);
            g.join(o, f as u32);
        }
    }
    (0..m.face_count() as u32).map(|f| g.find(f)).collect()
}
/// Remove what [`unseen`] finds: it costs faces and texture for nothing, and an inner wall pokes through the skin when
/// faces are reduced. Gives the number of pieces and walls that went.
pub fn drop_hidden(m: &Mesh) -> (Mesh, usize) {
    drop_hidden_but_glass(m, &[])
}
/// The same with faces of glass, `clear` (empty: none): they stay, and what is behind them can be seen.
pub fn drop_hidden_but_glass(m: &Mesh, clear: &[bool]) -> (Mesh, usize) {
    let glass: Vec<u32> = (0..clear.len() as u32).filter(|f| clear[*f as usize]).collect();
    let hidden = if glass.is_empty() { unseen(m) } else {
        let mut solid = unseen(&delete(m, Delete::Faces, &glass).mesh).into_iter();
        clear.iter().map(|c| !c && solid.next().unwrap_or(false)).collect()
    };
    let list: Vec<u32> = (0..m.face_count() as u32).filter(|f| hidden[*f as usize]).collect();
    // when nothing can be seen the faces look inwards, which is another matter
    if list.is_empty() || list.len() == m.face_count() {
        return (m.clone(), 0);
    }
    let group = regions(m, &hidden);
    let count = list.iter().map(|f| group[*f as usize]).collect::<HashSet<_>>().len();
    (delete(m, Delete::Faces, &list).mesh, count)
}

/// Points that stick out like needles go back between their neighbours.
fn pull_spikes(m: &Mesh) -> (Mesh, usize) {
    let t = Topo::new(m);
    let mut p = m.positions.to_vec();
    let size = m.bounds().size().length();
    let mut pulled = HashSet::new();
    for _ in 0..12 {
        let new: Vec<(u32, Vec3)> = (0..p.len() as u32)
            .into_par_iter()
            .with_min_len(1024)
            .filter_map(|v| {
                let near = &t.vert_edges()[v as usize];
                if near.len() < 3 || near.iter().any(|e| t.edge_valence(*e) != 2) {
                    return None;
                }
                // a needle closes to a point: the angles of its faces are tiny together
                let angle: f32 = t.vert_corners()[v as usize].iter().map(|c| { let (a, b) = (m.corner_verts[t.next(*c) as usize], m.corner_verts[t.prev(*c) as usize]); let q = p[v as usize]; let x = (p[a as usize] - q).angle_between(p[b as usize] - q); if x.is_finite() { x } else { 0.0 } }).sum();
                let mid = near.iter().map(|e| p[t.across(*e, v) as usize]).sum::<Vec3>() / near.len() as f32;
                let wide = near.iter().map(|e| p[t.across(*e, v) as usize].distance(mid)).fold(0.0, f32::max);
                let tall = p[v as usize].distance(mid);
                (angle < 0.6 && tall > wide * 3.0 && tall > size * 0.004).then_some((v, mid))
            })
            .collect();
        if new.is_empty() {
            break;
        }
        for (v, q) in new {
            p[v as usize] = q;
            pulled.insert(v);
        }
    }
    if pulled.is_empty() {
        return (m.clone(), 0);
    }
    let mut out = m.clone();
    set_positions(&mut out, p);
    (out, pulled.len())
}

/// Where a mesh is the mirror image of itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Symmetry {
    /// 0 = x, 1 = y, 2 = z
    pub axis: usize,
    /// place of the mirror along the axis
    pub at: f32,
    /// average distance between the shape and its mirror image, as part of its size
    pub error: f32,
}
/// The best mirror plane across an axis.
pub fn symmetry(m: &Mesh, axis: usize) -> Option<Symmetry> {
    let tree = MeshBvh::new(m);
    let b = m.bounds();
    let size = b.size().length();
    if tree.is_empty() || !(size > 0.0) || !size.is_finite() {
        return None;
    }
    // evenly over the surface, whatever the size of the faces
    let points = crate::parts::scatter(m, 1500);
    let error = |at: f32| points.par_iter().map(|p| { let mut q = *p; q[axis] = 2.0 * at - q[axis]; tree.nearest(q, size).map_or(size, |h| h.distance) }).sum::<f32>() / points.len() as f32 / size;
    let (mid, wide) = (b.center()[axis], b.size()[axis]);
    let mut best = (error(mid), mid);
    let mut step = wide * 0.02;
    for k in -4i32..=4 {
        let x = mid + k as f32 * step;
        let e = error(x);
        if e < best.0 {
            best = (e, x);
        }
    }
    for _ in 0..8 {
        step *= 0.5;
        for x in [best.1 - step, best.1 + step] {
            let e = error(x);
            if e < best.0 {
                best = (e, x);
            }
        }
    }
    Some(Symmetry { axis, at: best.1, error: best.0 })
}

/// Number of open edges, crowded edges (more than two faces) and loose pieces.
pub fn flaws(m: &Mesh) -> (usize, usize, usize) {
    let t = Topo::new(m);
    let mut n: HashMap<usize, usize> = HashMap::new();
    (0..m.edge_count() as u32).for_each(|e| *n.entry(t.edge_valence(e).min(3)).or_default() += 1);
    (n.get(&1).copied().unwrap_or(0), n.get(&3).copied().unwrap_or(0), vert_islands(m).1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::join::{Part, join};

    fn put(parts: &[(&Mesh, Vec3, f32)]) -> Mesh {
        join(&parts.iter().map(|(m, at, k)| Part { mesh: m, transform: Affine3A::from_scale_rotation_translation(Vec3::splat(*k), Quat::IDENTITY, *at), materials: None }).collect::<Vec<_>>())
    }
    #[test]
    fn a_wreck_becomes_whole() {
        let ball = Primitive::from_name("ico_sphere").unwrap().build();
        // two crumbs, a missing face, a needle, a doubled face, a point at infinity
        let mut m = put(&[(&ball, Vec3::ZERO, 1.0), (&ball, vec3(3.0, 0.0, 0.0), 0.01), (&ball, vec3(0.0, 3.0, 0.0), 0.02)]);
        m = delete(&m, Delete::OnlyFaces, &[5]).mesh;
        let mut p = m.positions.to_vec();
        let v = (0..ball.vert_count()).max_by(|a, b| p[*a].z.total_cmp(&p[*b].z)).unwrap();
        p[v] *= 9.0;
        set_positions(&mut m, p);
        let mut faces: Vec<Vec<u32>> = m.faces().map(|f| f.to_vec()).collect();
        faces.push(faces[40].clone());
        let n = m.vert_count() as u32;
        faces.push(vec![n, 0, 1]);
        let m = Mesh::from_polygons(m.positions.iter().copied().chain([Vec3::NAN]).collect(), &faces, &[]).unwrap();
        let (fixed, r) = repair(&m, &Repair::default());
        fixed.validate().unwrap();
        println!("{r:?}");
        assert_eq!((r.bad_points, r.crumbs, r.filled_holes, r.spikes, r.double_faces), (1, 2, 1, 1, 1));
        assert_eq!(flaws(&fixed), (0, 0, 1));
        assert!(fixed.bounds().size().max_element() < 2.3);
        // nothing to do the second time
        let (_, again) = repair(&fixed, &Repair::default());
        assert_eq!(again, Repaired::default());
    }
    #[test]
    fn inner_walls_are_taken_apart() {
        // two boxes that share a wall
        let mut m = Primitive::from_name("cube").unwrap().build();
        let s = m.bounds().size().x;
        m = put(&[(&m, Vec3::ZERO, 1.0), (&m, vec3(s, 0.0, 0.0), 1.0)]);
        let m = merge_by_distance(&m, &vec![true; m.vert_count()], 1e-4, false).mesh;
        assert_eq!(flaws(&m).1, 4);
        let (fixed, _) = repair(&m, &Repair::default());
        fixed.validate().unwrap();
        assert_eq!((flaws(&fixed).0, flaws(&fixed).1), (0, 0));
    }
    #[test]
    fn finds_the_mirror() {
        let mut m = Primitive::from_name("monkey").unwrap().build();
        m.positions = m.positions.iter().map(|p| *p + vec3(0.37, 0.0, 0.0)).collect();
        let s = symmetry(&m, 0).unwrap();
        assert!((s.at - 0.37).abs() < 0.01 && s.error < 0.002, "{s:?}");
        assert!(symmetry(&m, 1).unwrap().error > 0.01);
    }
    #[test]
    fn inner_shells_go() {
        let ball = |r: f32| Primitive::IcoSphere { subdivisions: 3, radius: r }.build();
        let (a, b, c) = (ball(1.0), ball(0.9), ball(0.2));
        let at = |m, x: f32| crate::join::Part { mesh: m, transform: Affine3A::from_translation(vec3(x, 0.0, 0.0)), materials: None };
        // a shell in a shell, and a small ball beside them
        let m = crate::join::join(&[at(&a, 0.0), at(&b, 0.0), at(&c, 2.0)]);
        let (new, n) = drop_hidden(&m);
        new.validate().unwrap();
        assert_eq!((n, new.face_count()), (1, a.face_count() + c.face_count()));
        assert_eq!(drop_hidden(&a).1, 0);
        // through a shell of glass one sees the one inside
        let clear: Vec<bool> = (0..m.face_count()).map(|f| f < a.face_count()).collect();
        assert_eq!(drop_hidden_but_glass(&m, &clear).1, 0);
    }
    /// A ball with a wall inside that hangs together with it at an opening, as generators make them.
    #[test]
    fn inner_walls_go() {
        let ball = Primitive::IcoSphere { subdivisions: 4, radius: 1.0 }.build();
        let (tri, _) = ball.triangulate();
        let tri: Vec<[u32; 3]> = tri.iter().map(|t| t.map(|c| ball.corner_verts[c as usize])).collect();
        let n = ball.vert_count() as u32;
        // the skin and its wall are open at the first face, a tunnel joins them
        let p: Vec<Vec3> = ball.positions.iter().copied().chain(ball.positions.iter().map(|p| *p * 0.98)).collect();
        let mut faces: Vec<[u32; 3]> = tri[1..].to_vec();
        faces.extend(tri[1..].iter().map(|t| [t[0] + n, t[2] + n, t[1] + n]));
        let [a, b, c] = tri[0];
        for (a, b) in [(a, b), (b, c), (c, a)] {
            faces.push([a, b, b + n]);
            faces.push([a, b + n, a + n]);
        }
        let m = Mesh::from_polygons(p, &faces, &[]).unwrap();
        let (new, walls) = drop_hidden(&m);
        new.validate().unwrap();
        let skin = |m: &Mesh| (0..m.face_count()).filter(|f| m.face_center(*f).length() > 0.985).count();
        assert!(walls == 1 && skin(&new) == skin(&m), "{walls} {} {}", skin(&new), skin(&m));
        assert!(new.face_count() < skin(&m) * 5 / 4, "{} of {}", new.face_count(), m.face_count());
        // where the wall comes through the skin by a hair's breadth it goes as well
        let mut q = m.clone();
        let v = n + tri[600][0];
        q.positions.make_mut()[v as usize] *= 1.03;
        let tip = q.positions[v as usize];
        let (new, _) = drop_hidden(&q);
        assert!(new.positions.iter().all(|p| p.distance(tip) > 1e-4) && skin(&new) == skin(&m), "{} {}", skin(&new), skin(&m));
        // a button half sunk into the skin is no such place
        let (big, small) = (Primitive::IcoSphere { subdivisions: 4, radius: 1.0 }.build(), Primitive::IcoSphere { subdivisions: 2, radius: 0.012 }.build());
        let both = put(&[(&big, Vec3::ZERO, 1.0), (&small, vec3(0.0, -1.0, 0.0), 1.0)]);
        let front = |m: &Mesh| (0..m.face_count()).filter(|f| m.face_center(*f).y < -1.001).count();
        let (new, _) = drop_hidden(&both);
        assert!(front(&both) > 20 && front(&new) == front(&both), "{} of {}", front(&new), front(&both));
        // what a shape key moves stays: it is seen when the mouth opens
        let mut q = m.clone();
        let mut open = q.positions.to_vec();
        open[n as usize + tri[600][0] as usize] *= 0.9;
        q.shape_keys = vec![ShapeKey { name: "Basis".into(), positions: q.positions.clone() }, ShapeKey { name: "aa".into(), positions: open.into() }];
        let inner = |m: &Mesh| m.positions.iter().filter(|p| p.length() < 0.985).count();
        let kept = inner(&drop_hidden(&q).0);
        assert!(kept > inner(&drop_hidden(&m).0) && kept < n as usize / 2, "{kept}");
        // a sheet has two sides that are seen, also one turned the wrong way
        let sheet = Primitive::Grid { size: 1.0, x_subdivisions: 4, y_subdivisions: 4 }.build();
        assert_eq!(drop_hidden(&sheet).1, 0);
    }
}
