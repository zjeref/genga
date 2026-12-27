//! Joining vertices.

use super::*;
use std::collections::HashSet;

/// Merge vertices: `target[v]` is the vertex that `v` becomes (itself: it stays). `moved` places some
/// of the survivors. Faces that collapse or double up go away; the vertices that others became stay,
/// even when nothing is left to join them to.
pub fn weld(m: &Mesh, target: &[u32], moved: &[(u32, Vec3)]) -> Edited {
    let mut b = Build::new(m);
    b.keep_verts = true;
    let gone: Vec<bool> = (0..m.vert_count()).map(|v| target[v] != v as u32).collect();
    let mut kept_faces: Vec<u32> = vec![];
    let mut new_faces: Vec<(u32, Vec<Vec<(u32, Src)>>)> = vec![];
    let mut near = vec![false; m.vert_count()];
    (0..m.vert_count()).filter(|v| gone[*v]).for_each(|v| near[target[v] as usize] = true);
    for f in 0..m.face_count() {
        let v = m.face_verts(f);
        if v.iter().any(|v| gone[*v as usize]) {
            b.kill_face(f as u32);
            let loops = simple_loops(m.face_range(f).map(|c| (target[m.corner_verts[c] as usize], Src::copy(c as u32))));
            if !loops.is_empty() {
                new_faces.push((f as u32, loops));
            }
        } else if v.iter().any(|v| near[*v as usize]) {
            kept_faces.push(f as u32);
        }
    }
    let mut seen: HashSet<(u64, u64)> = kept_faces.iter().map(|f| face_key(m.face_verts(*f as usize).iter().copied())).collect();
    for (f, loops) in new_faces {
        for l in loops {
            if seen.insert(face_key(l.iter().map(|c| c.0))) {
                b.face(f, l);
            }
        }
    }
    for (e, [x, y]) in m.edges.iter().enumerate() {
        if gone[*x as usize] || gone[*y as usize] {
            b.edge(target[*x as usize], target[*y as usize], e as u32);
        }
    }
    (0..m.vert_count()).filter(|v| gone[*v]).for_each(|v| b.kill_vert(v as u32));
    moved.iter().for_each(|(v, p)| b.set_position(*v, *p));
    let r = b.finish();
    let mut verts: Vec<u32> = (0..m.vert_count()).filter(|v| near[*v] && !gone[*v]).map(|v| r.verts[v]).collect();
    verts.retain(|v| *v != NONE);
    Edited { verts, ..Edited::new(r.mesh) }
}
/// Drop repeated neighbours; cut a polygon that visits a vertex twice into separate loops.
pub(super) fn simple_loops(corners: impl IntoIterator<Item = (u32, Src)>) -> Vec<Vec<(u32, Src)>> {
    let mut out = vec![];
    let mut stack: Vec<(u32, Src)> = vec![];
    for c in corners {
        if let Some(i) = stack.iter().position(|s| s.0 == c.0) {
            let l = stack.split_off(i);
            if l.len() > 2 {
                out.push(l);
            }
        }
        stack.push(c);
    }
    if stack.len() > 2 {
        out.push(stack);
    }
    out
}
/// The same for the same set of vertices, whatever the order.
pub(super) fn face_key(verts: impl Iterator<Item = u32>) -> (u64, u64) {
    verts.fold((0, 0), |k, v| {
        let mix = |x: u64| { let x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9); let x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb); x ^ (x >> 31) };
        (k.0.wrapping_add(mix(v as u64 + 0x9E3779B97F4A7C15)), k.1.wrapping_add(mix(v as u64 + 0x1234567890ABCDEF)))
    })
}

/// For every flagged vertex the first flagged one within `distance` (vertex order decides).
pub fn close_verts(m: &Mesh, verts: &[bool], distance: f32) -> Vec<u32> {
    let mut target: Vec<u32> = (0..m.vert_count() as u32).collect();
    let list = indices(verts);
    if list.len() < 2 || distance.is_nan() || distance < 0.0 {
        return target;
    }
    let b = Aabb::from_points(list.iter().map(|v| &m.positions[*v as usize]));
    // cells hold a few vertices each, and a ball of `distance` touches at most two per axis
    let cell = (distance * 2.0).max(b.size().max_element() / (list.len() as f32).sqrt()).max(1e-9) as f64;
    let at = |p: Vec3| ((p - b.min).as_dvec3() / cell).to_array();
    let key = |c: [i64; 3]| (c[0] as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (c[1] as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (c[2] as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    let mut cells: Vec<(u64, u32)> = list.par_iter().map(|v| (key(at(m.positions[*v as usize]).map(|x| x.floor() as i64)), *v)).collect();
    cells.par_sort_unstable();
    let bits = (cells.len() * 2).next_power_of_two().trailing_zeros().max(4);
    let slot = |k: u64| (k.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - bits)) as usize;
    let mut table = vec![NONE; 1 << bits];
    for i in 0..cells.len() {
        if i == 0 || cells[i].0 != cells[i - 1].0 {
            let mut s = slot(cells[i].0);
            while table[s] != NONE {
                s = (s + 1) & ((1 << bits) - 1);
            }
            table[s] = i as u32;
        }
    }
    let bucket = |k: u64| {
        let mut s = slot(k);
        while table[s] != NONE && cells[table[s] as usize].0 != k {
            s = (s + 1) & ((1 << bits) - 1);
        }
        let start = if table[s] == NONE { cells.len() } else { table[s] as usize };
        cells[start..].iter().take_while(move |c| c.0 == k).map(|c| c.1)
    };
    let r = distance as f64 / cell;
    let limit = distance * distance * (1.0 + 1e-6);
    for v in list {
        if target[v as usize] != v {
            continue;
        }
        let p = m.positions[v as usize];
        let c = at(p);
        let range = |i: usize| (c[i] - r).floor() as i64..=(c[i] + r).floor() as i64;
        for x in range(0) {
            for y in range(1) {
                for z in range(2) {
                    for u in bucket(key([x, y, z])) {
                        if u > v && target[u as usize] == u && m.positions[u as usize].distance_squared(p) <= limit {
                            target[u as usize] = v;
                        }
                    }
                }
            }
        }
    }
    target
}
/// Merge vertices that lie within `distance` of each other. `average`: into their middle, otherwise
/// into the first one.
pub fn merge_by_distance(m: &Mesh, verts: &[bool], distance: f32, average: bool) -> Edited {
    let target = close_verts(m, verts, distance);
    let mut moved = vec![];
    if average {
        let mut sum: std::collections::BTreeMap<u32, (Vec3, f32)> = Default::default();
        for (v, t) in target.iter().enumerate().filter(|(v, t)| **t != *v as u32) {
            let s = sum.entry(*t).or_insert((m.positions[*t as usize], 1.0));
            *s = (s.0 + m.positions[v], s.1 + 1.0);
        }
        moved = sum.into_iter().filter(|(t, (p, n))| (*p / *n).distance_squared(m.positions[*t as usize]) > 0.0).map(|(t, (p, n))| (t, p / n)).collect();
    }
    weld(m, &target, &moved)
}
/// Merge vertices into one, at `at` or in their middle.
pub fn merge_to(m: &Mesh, verts: &[u32], at: Option<Vec3>) -> Edited {
    let Some(first) = verts.iter().min().copied() else { return Edited::new(m.clone()) };
    let mut target: Vec<u32> = (0..m.vert_count() as u32).collect();
    verts.iter().for_each(|v| target[*v as usize] = first);
    let p = at.unwrap_or_else(|| verts.iter().map(|v| m.positions[*v as usize]).sum::<Vec3>() / verts.len() as f32);
    weld(m, &target, &[(first, p)])
}
/// Shrink every connected group of these edges into its middle.
pub fn collapse(m: &Mesh, edges: &[u32]) -> Edited {
    let mut u = Union::new(m.vert_count());
    edges.iter().for_each(|e| { u.join(m.edges[*e as usize][0], m.edges[*e as usize][1]); });
    let target: Vec<u32> = (0..m.vert_count() as u32).map(|v| u.find(v)).collect();
    let touched: std::collections::BTreeSet<u32> = edges.iter().flat_map(|e| m.edges[*e as usize]).collect();
    let mut sum: std::collections::BTreeMap<u32, (Vec3, f32)> = Default::default();
    for v in touched {
        let s = sum.entry(target[v as usize]).or_insert((Vec3::ZERO, 0.0));
        *s = (s.0 + m.positions[v as usize], s.1 + 1.0);
    }
    weld(m, &target, &sum.into_iter().map(|(v, (p, n))| (v, p / n)).collect::<Vec<_>>())
}
