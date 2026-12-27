//! Limbs around edges: a square tube along every edge, joined into one clean skin where they meet.
//! Subdivide the result once or twice for a round body.

use crate::carry::*;
use genga_core::glam::DVec3;
use genga_core::*;
use std::collections::{HashMap, HashSet, VecDeque};

/// Corners of the tubes, counter-clockwise around their direction.
const SQUARE: [[f32; 2]; 4] = [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]];
/// The same ring seen from the other side.
fn turned(r: [u32; 4]) -> [u32; 4] {
    [r[3], r[2], r[1], r[0]]
}
/// Perpendicular to `d`, close to the X axis.
fn side(d: Vec3) -> Vec3 {
    let a = if d.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    (a - d * d.dot(a)).normalize()
}
/// Turn `x` like `from` turns into `to`, on the shortest way.
fn carry_side(x: Vec3, from: Vec3, to: Vec3) -> Vec3 {
    let x = if from.dot(to) < -0.9999 { x } else { Quat::from_rotation_arc(from, to) * x };
    (x - to * to.dot(x)).try_normalize().unwrap_or_else(|| side(to))
}

/// Radii come from the vertex attribute "skin_radius" and are `radius` without one. `smoothing`
/// (0..1) rounds the places where three or more limbs meet.
pub fn skin(m: &Mesh, radius: f32, smoothing: f32) -> Mesh {
    let n = m.vert_count();
    if n == 0 {
        return m.clone();
    }
    let own = m.attributes.iter().find(|a| a.name == "skin_radius" && a.domain == Domain::Point);
    let radius: Vec<f32> = match own.map(|a| &a.data) {
        Some(AttributeData::Float(d)) if d.len() == n => d.to_vec(),
        Some(AttributeData::Vector(d)) if d.len() == n => d.iter().map(|v| v.x).collect(),
        _ => vec![radius; n],
    };
    let radius = |v: u32| if radius[v as usize].is_finite() { radius[v as usize].max(1e-6) } else { 1e-6 };
    // vertices in the same place count as one
    let mut same = Sets::new(n);
    let tiny = m.bounds().size().max_element().max(1e-6) * 1e-6;
    for e in m.edges.iter() {
        if m.positions[e[0] as usize].distance(m.positions[e[1] as usize]) <= tiny {
            same.join(e[0], e[1]);
        }
    }
    let mut known = HashSet::new();
    let edges: Vec<[u32; 2]> = m.edges.iter().map(|e| e.map(|v| same.find(v))).filter(|e| e[0] != e[1] && known.insert([e[0].min(e[1]), e[0].max(e[1])])).collect();
    let at = Rows::new(n, || edges.iter().enumerate().flat_map(|(i, e)| [(e[0], i as u32), (e[1], i as u32)]));
    let pos = |v: u32| m.positions[v as usize];
    let away = |e: u32, v: u32| {
        let [a, b] = edges[e as usize];
        (pos(if a == v { b } else { a }) - pos(v)).normalize_or(Vec3::Z)
    };

    let mut b = Build::with_capacity(m, edges.len() * 12, edges.len() * 12, edges.len() * 48);
    // ring at both ends of an edge, counter-clockwise when looking back at the node
    let mut ends = vec![[[NONE; 4]; 2]; edges.len()];
    let mut joints: Vec<u32> = vec![];
    let mut seen = vec![false; n];
    let mut queue = VecDeque::new();
    for root in 0..n as u32 {
        if seen[root as usize] || same.find(root) != root {
            continue;
        }
        seen[root as usize] = true;
        // (vertex, edge we came along, direction of travel, side of the frame)
        let start = match at.of(root as usize) {
            [] => (NONE, Vec3::Z),
            [e] => (NONE, away(*e, root)),
            [e, _] => (*e, -away(*e, root)),
            [e, ..] => (NONE, away(*e, root)),
        };
        queue.push_back((root, start.0, start.1, side(start.1)));
        while let Some((v, from, travel, x)) = queue.pop_front() {
            let (p, r) = (pos(v), radius(v));
            let list = at.of(v as usize);
            let mut set = |e: u32, ring: [u32; 4]| ends[e as usize][(edges[e as usize][1] == v) as usize] = ring;
            let square = |b: &mut Build, mid: Vec3, d: Vec3, x: Vec3, r: f32| SQUARE.map(|s| b.vert(mid + (x * s[0] + d.cross(x) * s[1]) * r, v));
            match list {
                [] => {
                    let (top, low) = (square(&mut b, p + Vec3::Z * r, Vec3::Z, x, r), square(&mut b, p - Vec3::Z * r, Vec3::Z, x, r));
                    tube(&mut b, low, top);
                    quad(&mut b, turned(low));
                    quad(&mut b, top);
                }
                [e] => {
                    let ring = square(&mut b, p, away(*e, v), carry_side(x, travel, away(*e, v)), r);
                    quad(&mut b, turned(ring));
                    set(*e, ring);
                }
                [e, f] if away(*e, v).dot(away(*f, v)) < 0.5 => {
                    let (back, on) = if *e == from { (*e, *f) } else { (*f, *e) };
                    let n = (travel + away(on, v)).normalize_or(travel);
                    let y = travel.cross(x);
                    let ring = SQUARE.map(|s| {
                        let c = (x * s[0] + y * s[1]) * r;
                        b.vert(p + c - travel * (c.dot(n) / travel.dot(n)), v)
                    });
                    set(back, turned(ring));
                    set(on, ring);
                }
                _ => {
                    let limbs: Vec<Limb> = list
                        .iter()
                        .map(|e| {
                            let [a, c] = edges[*e as usize];
                            let far = if a == v { c } else { a };
                            let room = match at.of(far as usize).len() { 1 => 0.8, 2 => 0.6, _ => 0.45 };
                            let d = away(*e, v);
                            Limb { dir: d, x: if *e == from { x } else { carry_side(x, travel, d) }, room: room * p.distance(pos(far)) }
                        })
                        .collect();
                    let first = b.pos.len() as u32;
                    let rings = joint(&mut b, v, p, r, &limbs);
                    joints.extend(first..b.pos.len() as u32);
                    list.iter().zip(rings).for_each(|(e, r)| set(*e, r));
                }
            }
            for e in list {
                let [a, c] = edges[*e as usize];
                let next = if a == v { c } else { a };
                if !std::mem::replace(&mut seen[next as usize], true) {
                    let d = away(*e, v);
                    queue.push_back((next, *e, d, carry_side(x, travel, d)));
                }
            }
        }
    }

    for (e, [v, w]) in edges.iter().enumerate() {
        let (a, z) = (ends[e][0], turned(ends[e][1]));
        let (p, q) = (pos(*v), pos(*w));
        let d = (q - p).normalize_or(Vec3::Z);
        let off = |r: [u32; 4], p: Vec3| r.map(|i| (b.pos[i as usize] - p).reject_from_normalized(d));
        let (s, t) = (off(a, p), off(z, q));
        let fit = |k: usize| (0..4).map(|i| s[i].dot(t[(i + k) % 4])).sum::<f32>();
        let k = (0..4).max_by(|a, b| fit(*a).total_cmp(&fit(*b))).unwrap();
        let z: [u32; 4] = std::array::from_fn(|i| z[(i + k) % 4]);
        let mid = |r: [u32; 4], b: &Build| r.iter().map(|i| b.pos[*i as usize]).sum::<Vec3>() * 0.25;
        let (from, to) = (mid(a, &b), mid(z, &b));
        // nearly square faces
        let length = p.distance(q).max(1e-12);
        let wide = radius(*v) + radius(*w);
        let steps = ((length / (0.8 * wide)).min(from.distance(to) / (0.5 * wide)) + 1e-3).clamp(1.0, 1000.0) as usize;
        let mut ring = a;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let next = if i == steps {
                z
            } else {
                let along = ((from.lerp(to, t) - p).dot(d) / length).clamp(0.0, 1.0);
                std::array::from_fn(|k| b.vert_mix(b.pos[a[k] as usize].lerp(b.pos[z[k] as usize], t), &[(*v, 1.0 - along), (*w, along)]))
            };
            tube(&mut b, ring, next);
            ring = next;
        }
    }

    let mut out = b.finish();
    let smoothing = if smoothing.is_finite() { smoothing.clamp(0.0, 1.0) } else { 0.0 };
    if smoothing > 0.0 && !joints.is_empty() {
        let mut slot: HashMap<u32, usize> = joints.iter().enumerate().map(|(i, v)| (*v, i)).collect();
        slot.retain(|v, _| (*v as usize) < out.vert_count());
        let mut near: Vec<Vec<u32>> = vec![vec![]; joints.len()];
        for e in out.edges.iter() {
            for (a, c) in [(e[0], e[1]), (e[1], e[0])] {
                if let Some(i) = slot.get(&a) {
                    near[*i].push(c);
                }
            }
        }
        let p = out.positions.make_mut();
        for _ in 0..4 {
            let next: Vec<Vec3> = near.iter().zip(&joints).map(|(l, v)| if l.is_empty() { p[*v as usize] } else { p[*v as usize].lerp(l.iter().map(|w| p[*w as usize]).sum::<Vec3>() / l.len() as f32, smoothing) }).collect();
            joints.iter().zip(next).for_each(|(v, q)| p[*v as usize] = q);
        }
    }
    out
}
fn quad(b: &mut Build, q: [u32; 4]) {
    q.iter().for_each(|v| b.corner(*v, NONE, NONE));
    b.end_face(NONE);
}
/// Four quads between two rings that run around the direction from `a` to `z`.
fn tube(b: &mut Build, a: [u32; 4], z: [u32; 4]) {
    for i in 0..4 {
        let j = (i + 1) % 4;
        quad(b, [a[i], a[j], z[j], z[i]]);
    }
}

struct Limb {
    dir: Vec3,
    x: Vec3,
    /// how far from the node its tube may start
    room: f32,
}
/// The skin around a node where limbs meet: makes its faces and returns the ring where each limb
/// starts. Which corners belong together is decided on a sphere around the node: there the squares
/// of the limbs never overlap, and the convex hull of their corners is always a proper surface.
fn joint(b: &mut Build, v: u32, p: Vec3, r: f32, limbs: &[Limb]) -> Vec<[u32; 4]> {
    let mut list: Vec<Limb> = limbs.iter().map(|l| Limb { ..*l }).collect();
    // nothing on one side of the node: a lid there keeps the node covered
    let mean = limbs.iter().map(|l| l.dir).sum::<Vec3>().normalize_or(Vec3::Z);
    if limbs.iter().all(|l| l.dir.dot(mean) > 0.3) {
        list.push(Limb { dir: -mean, x: carry_side(limbs[0].x, limbs[0].dir, -mean), room: r });
    }
    let n = list.len();
    // on the sphere: directions at least a little apart
    let mut dir: Vec<Vec3> = Vec::with_capacity(n);
    for (i, l) in list.iter().enumerate() {
        let mut d = l.dir;
        let mut turn = 0.05;
        while dir.iter().any(|o| o.dot(d) > 0.9992) && turn < 3.0 {
            d = Quat::from_axis_angle(Quat::from_axis_angle(l.dir, i as f32 * 2.4) * l.x, turn) * l.dir;
            turn += 0.05;
        }
        dir.push(d);
    }
    let gap: Vec<f32> = (0..n).map(|i| (0..n).filter(|j| *j != i).map(|j| dir[i].angle_between(dir[j])).fold(std::f32::consts::PI, f32::min)).collect();
    let mut seed = 7u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 12) as f64 / 1048576.0 - 0.5
    };
    let mut ball: Vec<DVec3> = vec![];
    // where the corners really go
    let mut place: Vec<Vec3> = vec![];
    for (i, l) in list.iter().enumerate() {
        let wide = (gap[i] * 0.45).min(0.8);
        let x = carry_side(l.x, l.dir, dir[i]);
        let start = (r / (l.dir.dot(dir[i]).clamp(-1.0, 1.0).acos().max(gap[i]) * 0.5).tan().max(1e-3)).max(0.3 * r).min(l.room);
        for s in SQUARE {
            let around = (x * s[0] + dir[i].cross(x) * s[1]) * std::f32::consts::FRAC_1_SQRT_2;
            // a little noise, so that no four corners are ambiguous
            ball.push(((dir[i] * wide.cos() + around * wide.sin()).as_dvec3() + DVec3::new(noise(), noise(), noise()) * 1e-4 * wide as f64).normalize());
            place.push(p + l.dir * start + (l.x * s[0] + l.dir.cross(l.x) * s[1]) * r);
        }
    }
    let limb = |c: u32| c / 4;
    let mut tris: Vec<[u32; 3]> = hull(&ball).unwrap_or_default();
    let lids = tris.iter().filter(|t| t.iter().all(|c| limb(*c) == limb(t[0]))).count();
    if lids != 2 * n {
        // cannot happen; still a closed shape
        return (0..n).map(|i| {
            let ring: [u32; 4] = std::array::from_fn(|k| b.vert(place[i * 4 + k], v));
            quad(b, turned(ring));
            ring
        }).take(limbs.len()).collect();
    }
    // every square becomes a fan around a point of its own, 4n + i
    tris.retain(|t| !t.iter().all(|c| limb(*c) == limb(t[0])));
    let open = tris.len();
    tris.extend((0..n as u32).flat_map(|i| (0..4).map(move |k| [4 * n as u32 + i, i * 4 + k, i * 4 + (k + 1) % 4])));

    // join corners of neighbours that are close, as long as the surface stays a sphere
    let mut group: Vec<Vec<u32>> = (0..4 * n as u32).map(|c| vec![c]).collect();
    let mut to: Vec<u32> = (0..5 * n as u32).collect();
    let mut close: Vec<(f32, u32, u32)> = tris[..open].iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).filter(|(a, c)| a < c && limb(*a) != limb(*c)).map(|(a, c)| (place[a as usize].distance(place[c as usize]), a, c)).filter(|x| x.0 < 0.9 * r).collect();
    close.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    for (_, a, c) in close {
        let (a, c) = (to[a as usize], to[c as usize]);
        if a == c || group[a as usize].iter().any(|i| group[c as usize].iter().any(|j| limb(*i) == limb(*j))) || place[a as usize].distance(place[c as usize]) > r {
            continue;
        }
        let near = |x: u32| -> HashSet<u32> { tris.iter().filter(|t| t.contains(&x)).flatten().copied().filter(|y| *y != x).collect() };
        if near(a).intersection(&near(c)).count() != 2 {
            continue;
        }
        let moved = std::mem::take(&mut group[c as usize]);
        let (k, l) = (group[a as usize].len() as f32, moved.len() as f32);
        place[a as usize] = (place[a as usize] * k + place[c as usize] * l) / (k + l);
        group[a as usize].extend(moved);
        to.iter_mut().filter(|t| **t == c).for_each(|t| *t = a);
        tris.iter_mut().flatten().filter(|t| **t == c).for_each(|t| *t = a);
        tris.retain(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]);
    }
    tris.retain(|t| t.iter().all(|c| *c < 4 * n as u32));

    let mut made: HashMap<u32, u32> = HashMap::new();
    let ids: Vec<u32> = (0..4 * n).map(|c| *made.entry(to[c]).or_insert_with(|| b.vert(place[to[c] as usize], v))).collect();
    // two triangles that make a good quad together
    let normal = |t: &[u32; 3]| { let q = t.map(|c| place[c as usize]); (q[1] - q[0]).cross(q[2] - q[0]).normalize_or_zero() };
    let mut sides: HashMap<(u32, u32), usize> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        (0..3).for_each(|k| { sides.insert((t[k], t[(k + 1) % 3]), i); });
    }
    let mut pairs: Vec<(f32, usize, usize, [u32; 4])> = vec![];
    for (i, t) in tris.iter().enumerate() {
        for k in 0..3 {
            let (a, c, d) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            let Some(j) = sides.get(&(c, a)).copied().filter(|j| *j > i) else { continue };
            let o = *tris[j].iter().find(|x| **x != a && **x != c).unwrap();
            let bend = normal(t).dot(normal(&tris[j]));
            let q = [a, o, c, d];
            let corner = |k: usize| {
                let p = [q[(k + 3) % 4], q[k], q[(k + 1) % 4]].map(|c| place[c as usize]);
                (p[0] - p[1]).normalize_or_zero().dot((p[2] - p[1]).normalize_or_zero()).abs()
            };
            let cost = (0..4).map(corner).sum::<f32>() + 2.0 * (1.0 - bend);
            if bend > 0.5 && o != d {
                pairs.push((cost, i, j, q));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut used = vec![false; tris.len()];
    for (cost, i, j, q) in pairs {
        if cost < 2.6 && !used[i] && !used[j] {
            (used[i], used[j]) = (true, true);
            quad(b, q.map(|c| ids[c as usize]));
        }
    }
    for (t, _) in tris.iter().zip(&used).filter(|x| !x.1) {
        t.iter().for_each(|c| b.corner(ids[*c as usize], NONE, NONE));
        b.end_face(NONE);
    }
    let ring = |i: usize| -> [u32; 4] { std::array::from_fn(|k| ids[i * 4 + k]) };
    if n > limbs.len() {
        quad(b, ring(n - 1));
    }
    (0..limbs.len()).map(ring).collect()
}

/// Triangles around points on a sphere, seen from outside counter-clockwise.
fn hull(p: &[DVec3]) -> Option<Vec<[u32; 3]>> {
    let far = |f: &dyn Fn(usize) -> f64| (0..p.len()).max_by(|a, b| f(*a).total_cmp(&f(*b)));
    let a = 0;
    let b = far(&|i| p[i].distance(p[a]))?;
    let c = far(&|i| (p[i] - p[a]).cross(p[b] - p[a]).length())?;
    let above = |t: [usize; 3], i: usize| (p[t[1]] - p[t[0]]).cross(p[t[2]] - p[t[0]]).dot(p[i] - p[t[0]]);
    let d = far(&|i| above([a, b, c], i).abs())?;
    let (b, c) = if above([a, b, c], d) > 0.0 { (c, b) } else { (b, c) };
    if above([a, b, c], d) == 0.0 {
        return None;
    }
    let mut faces = vec![[a, b, c], [a, d, b], [b, d, c], [c, d, a]];
    for i in (0..p.len()).filter(|i| ![a, b, c, d].contains(i)) {
        let (lit, dark): (Vec<[usize; 3]>, Vec<_>) = faces.iter().partition(|t| above(**t, i) > 0.0);
        let sides: HashSet<(usize, usize)> = lit.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).collect();
        if lit.is_empty() {
            return None;
        }
        faces = dark;
        // in the order of the lit faces, so that the result is the same every time
        for t in &lit {
            for (x, y) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                if !sides.contains(&(y, x)) {
                    faces.push([x, y, i]);
                }
            }
        }
    }
    Some(faces.into_iter().map(|t| t.map(|i| i as u32)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carry::measure::*;

    fn wires(p: &[[f32; 3]], e: &[[u32; 2]]) -> Mesh {
        Mesh::from_polygons(p.iter().map(|p| Vec3::from(*p)).collect(), &[] as &[Vec<u32>], e).unwrap()
    }
    fn check(m: &Mesh, r: f32, what: &str) -> Mesh {
        let s = skin(m, r, 0.0);
        s.validate().unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(open_edges(&s), 0, "{what}");
        assert!(volume(&s) > 0.0 || r > 1.0, "{what}");
        s
    }
    #[test]
    fn tubes_like_blender() {
        let star: Vec<[u32; 2]> = (1..7).map(|i| [0, i]).collect();
        let cross = [[0., 0., 0.], [1., 0., 0.], [-1., 0., 0.], [0., 1., 0.], [0., -1., 0.], [0., 0., 1.], [0., 0., -1.]];
        // (points, edges, counts, volume) measured in the real program
        for (what, p, e, count, vol) in [
            ("stick", &[[0., 0., 0.], [0., 0., 2.]][..], &[[0, 1]][..], (24, 44, 22), 0.5),
            ("point", &[[0., 0., 0.]], &[], (8, 12, 6), 0.125),
            ("cross", &cross, &star, (56, 108, 54), 1.3219),
            ("T", &[[0., 0., 0.], [0., 0., 1.], [1., 0., 1.], [-1., 0., 1.]], &[[0, 1], [1, 2], [1, 3]], (32, 60, 30), 0.7049),
        ] {
            let s = check(&wires(p, e), 0.25, what);
            assert_eq!(counts(&s), count, "{what}");
            assert_close(volume(&s), vol, vol * 0.1, what);
        }
        let bent = check(&wires(&[[0., 0., 0.], [0., 0., 1.], [1., 0., 1.]], &[[0, 1], [1, 2]]), 0.25, "bent");
        assert_close(volume(&bent), 0.5, 1e-4, "bent");
    }
    #[test]
    fn any_joint_is_closed() {
        let mut s = 5u32;
        let mut rnd = || { s = s.wrapping_mul(1664525).wrapping_add(1013904223); (s >> 16) as f32 / 65536.0 * 2.0 - 1.0 };
        for limbs in [2, 3, 4, 5, 8, 20, 60] {
            for round in 0..20 {
                let mut p = vec![[0.0; 3]];
                p.extend((0..limbs).map(|_| [rnd(), rnd(), if round % 2 == 0 { rnd() } else { rnd().abs() + 0.5 }]));
                let e: Vec<[u32; 2]> = (1..=limbs).map(|i| [0, i]).collect();
                check(&wires(&p, &e), 0.1, &format!("{limbs} limbs, round {round}"));
            }
        }
        // doubled edges, limbs in the same direction, a grid with loops
        check(&wires(&[[0., 0., 0.], [1., 0., 0.], [2., 0., 0.], [0., 1., 0.], [0., 1., 0.]], &[[0, 1], [0, 2], [0, 3], [3, 4], [1, 0]]), 0.1, "overlapping");
        let grid = Primitive::Grid { x_subdivisions: 6, y_subdivisions: 5, size: 2.0 }.build();
        let s = check(&grid, 0.05, "grid");
        assert!(s.faces().all(|f| f.len() == 4), "clean joints");
        check(&prim("monkey"), 0.01, "monkey");
        check(&prim("cube"), 5.0, "too thick");
        check(&prim("cube"), 0.0, "no radius").validate().unwrap();
    }
    #[test]
    fn data_and_radii() {
        let mut m = wires(&[[0., 0., 0.], [0., 0., 1.], [1., 0., 2.], [-1., 0., 2.]], &[[0, 1], [1, 2], [1, 3]]);
        m.attributes.push(Attribute { name: "skin_radius".into(), domain: Domain::Point, data: AttributeData::Float(vec![0.3, 0.2, 0.1, 0.1].into()) });
        m.vertex_groups = vec!["low".into()];
        m.deform = Deform::from_rows(&[vec![VertWeight { group: 0, weight: 1.0 }], vec![], vec![], vec![]]);
        let s = skin(&m, 9.0, 0.0);
        s.validate().unwrap();
        assert!((s.bounds().min.x + 1.07).abs() < 0.02 && s.positions.iter().any(|p| (*p - vec3(0.3, 0.3, 0.0)).length() < 1e-5));
        for v in 0..s.vert_count() {
            let w = s.deform.of(v).first().map_or(0.0, |w| w.weight);
            assert!((w - (1.0 - s.positions[v].z).clamp(0.0, 1.0)).abs() < 0.25, "weights fade along the limb");
        }
        let round = skin(&m, 9.0, 0.5);
        assert!(round.vert_count() == s.vert_count() && volume(&round) < volume(&s));
    }
}
