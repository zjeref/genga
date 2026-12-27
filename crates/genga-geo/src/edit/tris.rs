//! Triangles and quads.

use super::*;

/// Triangulate a simple polygon given by `ring` (counter-clockwise indices into `pts`; bridges to
/// holes may visit a point twice). Diagonals are flipped until the triangles are as round as they get.
pub(super) fn triangulate_polygon(pts: &[Vec2], ring: &[u32]) -> Vec<[u32; 3]> {
    let mut tris = ear_clip(pts, ring);
    round_out(pts, &mut tris);
    tris
}
fn cross(a: Vec2, b: Vec2, c: Vec2) -> f64 {
    let (a, b, c) = (a.as_dvec2(), b.as_dvec2(), c.as_dvec2());
    (b - a).perp_dot(c - a)
}
fn ear_clip(pts: &[Vec2], ring: &[u32]) -> Vec<[u32; 3]> {
    let n = ring.len();
    let mut out = Vec::with_capacity(n.saturating_sub(2));
    if n < 3 {
        return out;
    }
    let p = |i: usize| pts[ring[i] as usize];
    let (mut next, mut prev): (Vec<usize>, Vec<usize>) = ((0..n).map(|i| (i + 1) % n).collect(), (0..n).map(|i| (i + n - 1) % n).collect());
    let reflex = |i: usize, next: &[usize], prev: &[usize]| cross(p(prev[i]), p(i), p(next[i])) <= 0.0;
    // only reflex corners can lie inside an ear
    let mut bad: Vec<usize> = (0..n).filter(|i| reflex(*i, &next, &prev)).collect();
    let mut alive = vec![true; n];
    let (mut i, mut left, mut stuck) = (0, n, 0);
    while left > 3 {
        let (a, c) = (prev[i], next[i]);
        let (pa, pb, pc) = (p(a), p(i), p(c));
        let ear = cross(pa, pb, pc) > 0.0
            && bad.iter().all(|&k| {
                let q = p(k);
                k == a || k == i || k == c || !alive[k] || q == pa || q == pb || q == pc || !(cross(pa, pb, q) >= 0.0 && cross(pb, pc, q) >= 0.0 && cross(pc, pa, q) >= 0.0)
            });
        // nothing fits any more: degenerate rest, clip whatever comes
        if ear || stuck > left {
            out.push([ring[a], ring[i], ring[c]]);
            alive[i] = false;
            (next[a], prev[c]) = (c, a);
            left -= 1;
            stuck = 0;
            bad.retain(|k| alive[*k] && (!(*k == a || *k == c) || reflex(*k, &next, &prev)));
            // skipping one corner spreads the ears around the outline instead of making a fan
            i = next[c];
        } else {
            stuck += 1;
            i = c;
        }
    }
    out.push([ring[prev[i]], ring[i], ring[next[i]]]);
    out
}
/// Delaunay flips.
fn round_out(pts: &[Vec2], tris: &mut [[u32; 3]]) {
    let mut at: std::collections::HashMap<(u32, u32), usize> = Default::default();
    for (k, t) in tris.iter().enumerate() {
        (0..3).for_each(|i| { at.insert((t[i], t[(i + 1) % 3]), k); });
    }
    let mut todo: Vec<(u32, u32)> = at.keys().copied().filter(|(a, b)| a < b).collect();
    todo.sort_unstable();
    let mut budget = tris.len() * 30;
    let p = |i: u32| pts[i as usize].as_dvec2();
    while let Some((a, b)) = todo.pop() {
        if budget == 0 {
            break;
        }
        let (Some(&s), Some(&t)) = (at.get(&(a, b)), at.get(&(b, a))) else { continue };
        let far = |k: usize| tris[k].iter().copied().find(|v| *v != a && *v != b);
        let (Some(c), Some(d)) = (far(s), far(t)) else { continue };
        if s == t || c == d || at.contains_key(&(c, d)) || at.contains_key(&(d, c)) {
            continue;
        }
        // is d inside the circle through a, b, c?
        let (u, v, w) = (p(a) - p(d), p(b) - p(d), p(c) - p(d));
        let det = u.length_squared() * v.perp_dot(w) - v.length_squared() * u.perp_dot(w) + w.length_squared() * u.perp_dot(v);
        let size = u.length_squared().max(v.length_squared()).max(w.length_squared());
        let convex = (p(d) - p(c)).perp_dot(p(b) - p(c)) > 1e-9 * size && (p(a) - p(c)).perp_dot(p(d) - p(c)) > 1e-9 * size;
        if det > 1e-9 * size * size && convex {
            budget -= 1;
            tris[s] = [c, d, b];
            tris[t] = [d, c, a];
            at.remove(&(a, b));
            at.remove(&(b, a));
            for k in [s, t] {
                (0..3).for_each(|i| { at.insert((tris[k][i], tris[k][(i + 1) % 3]), k); });
            }
            todo.extend([(a, d), (d, b), (b, c), (c, a)].map(|(x, y)| (x.min(y), x.max(y))));
        }
    }
}
/// Axes of a plane with this normal.
pub(crate) fn plane(n: Vec3) -> (Vec3, Vec3) {
    let u = n.any_orthonormal_vector();
    (u, n.cross(u))
}

/// How quads are cut in two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuadCut {
    /// the diagonal that does not fold, else the shorter one
    #[default]
    Best,
    Shortest,
    Longest,
    /// always from the first corner
    Fixed,
}
/// Cut faces into triangles.
pub fn triangulate(m: &Mesh, faces: &[u32], quads: QuadCut) -> Edited {
    let mut b = Build::new(m);
    let mut out = vec![];
    for f in faces {
        let r = m.face_range(*f as usize);
        let v = m.face_verts(*f as usize);
        let tris: Vec<[u32; 3]> = match v.len() {
            3 => {
                out.push(*f);
                continue;
            }
            4 => {
                let p: [Vec3; 4] = std::array::from_fn(|i| m.positions[v[i] as usize]);
                let good = |a: usize, b: usize, c: usize, d: usize| (p[b] - p[a]).cross(p[c] - p[a]).dot((p[c] - p[a]).cross(p[d] - p[a])) > 0.0;
                let shorter = p[2].distance_squared(p[0]) <= p[3].distance_squared(p[1]) * 1.0001;
                let first = match quads {
                    QuadCut::Best => { let (x, y) = (good(0, 1, 2, 3), good(1, 2, 3, 0)); if x == y { shorter } else { x } }
                    QuadCut::Shortest => shorter,
                    QuadCut::Longest => !shorter,
                    QuadCut::Fixed => true,
                };
                if first { vec![[0, 1, 2], [0, 2, 3]] } else { vec![[0, 1, 3], [1, 2, 3]] }
            }
            n => {
                let (x, y) = plane(m.face_normal_raw(*f as usize).normalize_or(Vec3::Z));
                let pts: Vec<Vec2> = v.iter().map(|v| { let p = m.positions[*v as usize]; vec2(p.dot(x), p.dot(y)) }).collect();
                triangulate_polygon(&pts, &(0..n as u32).collect::<Vec<_>>())
            }
        };
        b.kill_face(*f);
        for t in tris {
            out.push(b.face(*f, t.map(|i| (v[i as usize], Src::copy(r.start as u32 + i)))));
        }
    }
    Edited::faces(b.finish(), out)
}

/// Join pairs of triangles into quads, best pairs first. `face_angle`: how much the two may bend,
/// `shape_angle`: how far corners may be from square (radians). Seams, sharp edges, material borders
/// and UV island borders stay.
pub fn tris_to_quads(m: &Mesh, faces: &[u32], face_angle: f32, shape_angle: f32) -> Edited {
    let t = Topo::new(m);
    let mut sel = mask(m.face_count(), faces);
    (0..m.face_count()).for_each(|f| sel[f] &= m.face_range(f).len() == 3);
    let mut pairs: Vec<(f32, u32, u32, u32)> = vec![];
    for (e, c) in t.edge_corners().iter().enumerate() {
        let [a, b] = *c else { continue };
        let (f, g) = (t.face_of(a), t.face_of(b));
        if !sel[f as usize] || !sel[g as usize] || !crate::select::is_manifold(&t, e as u32) || m.material_of(f as usize) != m.material_of(g as usize) {
            continue;
        }
        let marked = |x: &Buf<u8>| x.get(e).is_some_and(|s| *s != 0);
        let uv_cut = m.uv_maps.iter().filter(|u| !u.data.is_empty()).any(|u| u.data[a as usize].distance(u.data[t.next(b) as usize]) > 1e-4 || u.data[b as usize].distance(u.data[t.next(a) as usize]) > 1e-4);
        if marked(&m.edge_seam) || marked(&m.edge_sharp) || uv_cut {
            continue;
        }
        let n = |f: u32| m.face_normal_raw(f as usize).normalize_or_zero();
        let bend = n(f).dot(n(g)).clamp(-1.0, 1.0).acos();
        // a, far corner of g, b, far corner of f
        let p = |c: u32| m.positions[m.corner_verts[c as usize] as usize];
        let q = [p(a), p(t.prev(b)), p(b), p(t.prev(a))];
        let skew = (0..4).map(|i| { let (x, y) = ((q[(i + 3) % 4] - q[i]).normalize_or_zero(), (q[(i + 1) % 4] - q[i]).normalize_or_zero()); (x.dot(y).clamp(-1.0, 1.0).acos() - std::f32::consts::FRAC_PI_2).abs() }).fold(0.0, f32::max);
        if bend <= face_angle + 1e-5 && skew <= shape_angle + 1e-5 {
            pairs.push((bend + skew, e as u32, a, b));
        }
    }
    pairs.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
    let mut b = Build::new(m);
    let mut out = vec![];
    for (_, _, x, y) in pairs {
        let (f, g) = (t.face_of(x), t.face_of(y));
        if sel[f as usize] && sel[g as usize] {
            (sel[f as usize], sel[g as usize]) = (false, false);
            b.kill_face(f);
            b.kill_face(g);
            let at = |c: u32| (m.corner_verts[c as usize], Src::copy(c));
            out.push(b.face(f, [at(x), at(t.prev(y)), at(y), at(t.prev(x))]));
        }
    }
    out.extend(faces.iter().copied().filter(|f| !b.is_dead(*f)));
    Edited::faces(b.finish(), out)
}
