//! Fast mesh building shared by the importers: welding points and finding edges in parallel, and
//! turning a file's normals into smooth flags, sharp edges or custom normals.

use genga_core::*;
use rayon::prelude::*;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

fn atomics(n: usize) -> Vec<AtomicU32> {
    (0..n).into_par_iter().with_min_len(1 << 16).map(|_| AtomicU32::new(0)).collect()
}
fn plain(v: Vec<AtomicU32>) -> Vec<u32> {
    v.into_par_iter().with_min_len(1 << 16).map(|a| a.into_inner()).collect()
}
/// Running total; returns the sum of everything.
fn prefix_sum(counts: &mut [u32]) -> u32 {
    let mut sum = 0;
    for c in counts {
        sum += std::mem::replace(c, sum);
    }
    sum
}

fn hash_point(p: &Vec3) -> u64 {
    // -0.0 and 0.0 are the same place
    let [x, y, z] = p.to_array().map(|v| (v + 0.0).to_bits() as u64);
    let h = (x | y << 32).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let h = (h ^ h >> 32 ^ z.wrapping_mul(0xC2B2_AE3D_27D4_EB4F)).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    h ^ h >> 29
}

/// Give equal points one number: returns the number of each point, and for each number the first
/// point that has it. Numbers follow the order of first appearance.
pub fn weld(points: &[Vec3]) -> (Vec<u32>, Vec<u32>) {
    const PARTS: usize = 64;
    let n = points.len();
    let part = |h: u64| (h >> 58) as usize;
    let hashes: Vec<u64> = points.par_iter().with_min_len(1 << 14).map(hash_point).collect();
    // sort point numbers into 64 parts by hash, keeping their order inside a part
    let size = n.div_ceil(rayon::current_num_threads() * 4).max(1 << 14);
    let mut starts: Vec<u32> = hashes.par_chunks(size).flat_map_iter(|c| {
        let mut k = [0u32; PARTS];
        c.iter().for_each(|h| k[part(*h)] += 1);
        k
    }).collect();
    let chunks = starts.len() / PARTS;
    let mut bounds = [0u32; PARTS + 1];
    let mut sum = 0;
    for p in 0..PARTS {
        for c in 0..chunks {
            sum += std::mem::replace(&mut starts[c * PARTS + p], sum);
        }
        bounds[p + 1] = sum;
    }
    let order = atomics(n);
    hashes.par_chunks(size).zip(starts.par_chunks_mut(PARTS)).enumerate().for_each(|(c, (hs, at))| {
        for (i, h) in hs.iter().enumerate() {
            let a = &mut at[part(*h)];
            order[*a as usize].store((c * size + i) as u32, Relaxed);
            *a += 1;
        }
    });
    let order = plain(order);
    let first = atomics(n);
    (0..PARTS).into_par_iter().for_each(|p| {
        let mine = &order[bounds[p] as usize..bounds[p + 1] as usize];
        let mask = (mine.len() * 2).next_power_of_two().max(2) - 1;
        let mut table = vec![u32::MAX; mask + 1];
        for &i in mine {
            let mut at = hashes[i as usize] as usize & mask;
            loop {
                match table[at] {
                    u32::MAX => {
                        table[at] = i;
                        first[i as usize].store(i, Relaxed);
                        break;
                    }
                    k if points[k as usize] == points[i as usize] => {
                        first[i as usize].store(k, Relaxed);
                        break;
                    }
                    _ => at = (at + 1) & mask,
                }
            }
        }
    });
    let mut map = plain(first);
    let mut unique = vec![];
    for i in 0..n {
        let f = map[i] as usize;
        if f == i {
            map[i] = unique.len() as u32;
            unique.push(i as u32);
        } else {
            map[i] = map[f];
        }
    }
    (map, unique)
}

/// Faces as flat arrays.
#[derive(Clone, Debug, Default)]
pub struct Polygons {
    /// `faces + 1` entries
    pub offsets: Vec<u32>,
    pub corners: Vec<u32>,
}
impl Polygons {
    pub fn triangles(corners: Vec<u32>) -> Self {
        Polygons { offsets: (0..=corners.len() as u32 / 3).map(|i| i * 3).collect(), corners }
    }
    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }
    /// Faces that a mesh cannot hold: a corner used twice in a row, fewer than 3 corners, a vertex
    /// number out of range.
    pub fn is_bad(&self, f: usize, verts: usize) -> bool {
        let c = &self.corners[self.offsets[f] as usize..self.offsets[f + 1] as usize];
        c.len() < 3 || c.iter().any(|v| *v as usize >= verts) || (0..c.len()).any(|i| c[i] == c[(i + 1) % c.len()])
    }
}

/// Assemble a mesh. `faces` must be free of bad faces (see [`Polygons::is_bad`]).
pub fn mesh(positions: Vec<Vec3>, faces: Polygons, loose_edges: &[[u32; 2]]) -> Mesh {
    let (edges, corner_edges) = edges(positions.len(), &faces, loose_edges);
    Mesh {
        positions: positions.into(),
        edges: edges.into(),
        face_offsets: if faces.len() == 0 { Buf::new() } else { faces.offsets.into() },
        corner_verts: faces.corners.into(),
        corner_edges: corner_edges.into(),
        ..Default::default()
    }
}

/// Unique edges (sorted by their lower, then higher vertex) and the edge each corner starts.
fn edges(verts: usize, faces: &Polygons, loose: &[[u32; 2]]) -> (Vec<[u32; 2]>, Vec<u32>) {
    let nc = faces.corners.len();
    let total = nc + loose.len();
    let ends = atomics(total);
    // (lower, higher) vertex of every corner's edge; loose edges come after the corners
    let pairs: Vec<[u32; 2]> = {
        let next = &ends;
        (0..faces.len()).into_par_iter().with_min_len(1 << 14).for_each(|f| {
            let (a, b) = (faces.offsets[f], faces.offsets[f + 1]);
            for c in a..b {
                let n = if c + 1 == b { a } else { c + 1 };
                next[c as usize].store(faces.corners[n as usize], Relaxed);
            }
        });
        (0..total).into_par_iter().with_min_len(1 << 14).map(|i| {
            let [a, b] = if i < nc { [faces.corners[i], next[i].load(Relaxed)] } else { loose[i - nc] };
            [a.min(b), a.max(b)]
        }).collect()
    };
    let counts = atomics(verts + 1);
    pairs.par_iter().with_min_len(1 << 14).for_each(|p| {
        counts[p[0] as usize].fetch_add(1, Relaxed);
    });
    let mut starts = plain(counts);
    prefix_sum(&mut starts);
    let fill: Vec<AtomicU32> = starts.par_iter().with_min_len(1 << 16).map(|s| AtomicU32::new(*s)).collect();
    let slots = ends;
    pairs.par_iter().enumerate().with_min_len(1 << 14).for_each(|(i, p)| {
        slots[fill[p[0] as usize].fetch_add(1, Relaxed) as usize].store(i as u32, Relaxed);
    });
    let mut slots = plain(slots);
    // one slice of `slots` per lower vertex; sort it by the higher one, count what is different
    let cut = |v: &mut [u32], f: &(dyn Fn(usize, &mut [u32]) + Sync)| {
        let step = verts.div_ceil(rayon::current_num_threads() * 8).max(1 << 12);
        let (mut rest, mut parts) = (v, vec![]);
        for a in (0..verts).step_by(step) {
            let b = (a + step).min(verts);
            let (mine, r) = std::mem::take(&mut rest).split_at_mut((starts[b] - starts[a]) as usize);
            parts.push((a, b, mine));
            rest = r;
        }
        parts.into_par_iter().for_each(|(a, b, mine)| {
            for v in a..b {
                let base = starts[a];
                f(v, &mut mine[(starts[v] - base) as usize..(starts[v + 1] - base) as usize]);
            }
        });
    };
    let count = atomics(verts + 1);
    cut(&mut slots, &|v, s| {
        s.sort_unstable_by_key(|i| (pairs[*i as usize][1], *i));
        let unique = s.iter().enumerate().filter(|(k, i)| *k == 0 || pairs[**i as usize] != pairs[s[k - 1] as usize]).count();
        count[v].store(unique as u32, Relaxed);
    });
    let mut first_edge = plain(count);
    let n = prefix_sum(&mut first_edge);
    let edge_of = atomics(total);
    let sample = atomics(n as usize);
    cut(&mut slots, &|v, s| {
        let mut e = first_edge[v];
        for (k, i) in s.iter().enumerate() {
            if k > 0 && pairs[*i as usize] != pairs[s[k - 1] as usize] {
                e += 1;
            }
            if k == 0 || pairs[*i as usize] != pairs[s[k - 1] as usize] {
                sample[e as usize].store(*i, Relaxed);
            }
            edge_of[*i as usize].store(e, Relaxed);
        }
    });
    let edges = sample.into_par_iter().with_min_len(1 << 14).map(|i| pairs[i.into_inner() as usize]).collect();
    let mut edge_of = plain(edge_of);
    edge_of.truncate(nc);
    (edges, edge_of)
}

/// Vertices for formats that keep normals, UVs and colours on them: one per group of corners that are
/// the `same`. Gives the corner that stands for each vertex, and the vertex of every corner.
pub fn split_corners(m: &Mesh, same: &dyn Fn(usize, usize) -> bool) -> (Vec<u32>, Vec<u32>) {
    let mut head = vec![u32::MAX; m.vert_count()];
    let (mut first, mut next): (Vec<u32>, Vec<u32>) = (Vec::with_capacity(m.vert_count()), Vec::with_capacity(m.vert_count()));
    let numbers = m.corner_verts.iter().enumerate().map(|(c, v)| {
        let v = *v as usize;
        let mut i = head[v];
        while i != u32::MAX {
            if same(first[i as usize] as usize, c) {
                return i;
            }
            i = next[i as usize];
        }
        first.push(c as u32);
        next.push(head[v]);
        head[v] = first.len() as u32 - 1;
        head[v]
    }).collect();
    (first, numbers)
}

/// Take over the normals a file gives per corner. When smooth and sharp flags can reproduce them the
/// mesh gets those (and stays easy to edit), otherwise it keeps them as custom normals. Flags that
/// the mesh has already are tried first.
pub fn set_normals(m: &mut Mesh, normals: Vec<Vec3>) {
    if m.face_count() == 0 || normals.len() != m.corner_count() {
        return;
    }
    let fits = |m: &Mesh| {
        let have = corner_normals(m);
        let off = have.par_iter().zip(&normals).with_min_len(4096).filter(|(a, b)| a.dot(**b) < 0.9986).count(); // 3 degrees
        off * 1000 <= normals.len()
    };
    if !m.face_smooth.is_empty() && fits(m) {
        return;
    }
    let fnrm = m.face_normals();
    let smooth: Vec<u8> = (0..m.face_count()).into_par_iter().with_min_len(4096).map(|f| !m.face_range(f).all(|c| normals[c].dot(fnrm[f]) > 0.9995) as u8).collect();
    (m.face_smooth, m.edge_sharp) = (Buf::new(), Buf::new());
    if !smooth.contains(&1) {
        return;
    }
    const SAME: f32 = 0.9998; // about 1 degree
    m.edge_sharp = sharp_edges(m, &normals, SAME);
    if smooth.contains(&0) {
        m.face_smooth = smooth.into();
        if fits(m) {
            return;
        }
    }
    m.set_smooth(true);
    if !fits(m) {
        // only clear breaks stay marked, for when the custom normals are removed
        m.edge_sharp = sharp_edges(m, &normals, 0.95);
        m.corner_normals = normals.into();
    }
}
/// Edges where the normals of the two sides differ.
fn sharp_edges(m: &Mesh, normals: &[Vec3], same: f32) -> Buf<u8> {
    // per edge: corner at its first vertex and corner at its second vertex, of the first face seen
    let mut seen = vec![[u32::MAX; 2]; m.edge_count()];
    let mut sharp = vec![0u8; m.edge_count()];
    for f in 0..m.face_count() {
        let r = m.face_range(f);
        for c in r.clone() {
            let n = if c + 1 == r.end { r.start } else { c + 1 };
            let e = m.corner_edges[c] as usize;
            let pair = if m.edges[e][0] == m.corner_verts[c] { [c as u32, n as u32] } else { [n as u32, c as u32] };
            if seen[e][0] == u32::MAX {
                seen[e] = pair;
            } else if (0..2).any(|k| normals[seen[e][k] as usize].dot(normals[pair[k] as usize]) < same) {
                sharp[e] = 1;
            }
        }
    }
    if sharp.contains(&1) { sharp.into() } else { Buf::new() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn welding_keeps_order_and_ignores_the_sign_of_zero() {
        let mut p: Vec<Vec3> = (0..100_000).map(|i| vec3((i % 1000) as f32, (i / 7 % 13) as f32, -0.0)).collect();
        p[5].z = 0.0;
        let (map, unique) = weld(&p);
        assert_eq!((map[0], map[1], unique[0], unique[1]), (0, 1, 0, 1));
        for i in 0..p.len() {
            assert_eq!(p[unique[map[i] as usize] as usize], p[i]);
            assert!(unique[map[i] as usize] as usize <= i);
        }
        assert!(unique.windows(2).all(|w| w[0] < w[1]));
        let set: std::collections::HashSet<_> = p.iter().map(|p| p.to_array().map(|v| (v + 0.0).to_bits())).collect();
        assert_eq!(set.len(), unique.len());
    }
    #[test]
    fn edges_match_the_slow_way() {
        let g = Primitive::from_name("monkey").unwrap().build();
        let m = mesh(g.positions.to_vec(), Polygons { offsets: g.face_offsets.to_vec(), corners: g.corner_verts.to_vec() }, &[[3, 1], [0, 200]]);
        m.validate().unwrap();
        let set: std::collections::HashSet<_> = m.edges.iter().copied().collect();
        assert_eq!(set.len(), m.edge_count());
        assert!(m.edge_count() >= g.edge_count() && m.edge_count() <= g.edge_count() + 2);
        mesh(vec![], Polygons::default(), &[]).validate().unwrap();
        assert_eq!(mesh(vec![Vec3::ZERO, Vec3::X], Polygons::default(), &[[1, 0]]).edges[0], [0, 1]);
    }
    #[test]
    fn normals_become_flags_when_they_can() {
        let mut m = Primitive::from_name("cylinder").unwrap().build();
        m.set_smooth_by_angle(0.6);
        let want = corner_normals(&m);
        let mut n = Mesh { face_smooth: Buf::new(), edge_sharp: Buf::new(), ..m.clone() };
        set_normals(&mut n, want.clone());
        assert!(n.corner_normals.is_empty() && !n.edge_sharp.is_empty());
        let got = corner_normals(&n);
        assert!(got.iter().zip(&want).all(|(a, b)| a.dot(*b) > 0.9999));
        // bent normals cannot be flags
        let bent: Vec<Vec3> = want.iter().map(|w| (*w + Vec3::Z).normalize_or(Vec3::Z)).collect();
        set_normals(&mut n, bent.clone());
        assert_eq!(&*n.corner_normals, &bent[..]);
        let mut flat = Primitive::from_name("cube").unwrap().build();
        let n = corner_normals(&flat);
        set_normals(&mut flat, n);
        assert!(flat.face_smooth.is_empty() && flat.edge_sharp.is_empty() && flat.corner_normals.is_empty());
    }
}
