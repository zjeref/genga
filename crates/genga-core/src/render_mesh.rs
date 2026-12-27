//! Triangles ready to draw: what renderers and the viewport consume.

use crate::*;
use std::sync::{Arc, atomic::{AtomicU64, Ordering}};

/// An indexed triangle mesh with one normal/uv/colour per vertex. Vertices of the source [`Mesh`]
/// are duplicated only where a hard edge or UV seam needs it.
#[derive(Clone, Debug, Default)]
pub struct RenderMesh {
    pub positions: Buf<Vec3>,
    pub normals: Buf<Vec3>,
    /// active UV map; empty = no UVs
    pub uvs: Buf<Vec2>,
    /// active colour attribute; empty = none
    pub colors: Buf<[f32; 4]>,
    pub indices: Buf<[u32; 3]>,
    /// per triangle: material slot
    pub tri_material: Buf<u32>,
    /// per triangle: source face
    pub tri_face: Buf<u32>,
    /// per vertex: source vertex
    pub vert_source: Buf<u32>,
    pub bounds: Aabb,
    /// Two meshes with equal `topology` differ only in `positions`/`normals`/`bounds` (an animated
    /// character). Renderers then refit instead of rebuilding.
    pub topology: u64,
}

static NEXT_TOPOLOGY: AtomicU64 = AtomicU64::new(1);

impl RenderMesh {
    pub fn new_topology_id() -> u64 {
        NEXT_TOPOLOGY.fetch_add(1, Ordering::Relaxed)
    }
    pub fn tri_count(&self) -> usize {
        self.indices.len()
    }

    /// Convert a polygon mesh. Normals follow face_smooth, edge_sharp and custom corner normals.
    pub fn from_mesh(m: &Mesh) -> RenderMesh {
        let (tris, tri_face) = m.triangulate();
        let corner_n = corner_normals(m);
        let uv = m.uv_maps.get(m.active_uv).filter(|u| u.data.len() == m.corner_count());
        let col = m.colors.get(m.active_color).filter(|c| !c.data.is_empty());
        let mut out = RenderMesh { topology: Self::new_topology_id(), ..Default::default() };
        let (mut pos, mut nrm, mut uvs, mut cols, mut src) = (Vec::with_capacity(m.vert_count()), Vec::with_capacity(m.vert_count()), vec![], vec![], Vec::with_capacity(m.vert_count()));
        // per source vertex, a linked list of the render vertices already made for it
        let mut head = vec![u32::MAX; m.vert_count()];
        let mut next: Vec<u32> = Vec::with_capacity(m.vert_count());
        let mut corner_vert = vec![0u32; m.corner_count()];
        for c in 0..m.corner_count() {
            let v = m.corner_verts[c] as usize;
            let n = corner_n[c];
            let t = uv.map(|u| u.data[c]);
            let k = col.map(|a| a.data[if a.domain == Domain::Corner { c } else { v }]);
            let mut r = head[v];
            while r != u32::MAX {
                let i = r as usize;
                if nrm[i] == n && t.is_none_or(|t| uvs[i] == t) && k.is_none_or(|k| cols[i] == k) {
                    break;
                }
                r = next[i];
            }
            if r == u32::MAX {
                r = pos.len() as u32;
                pos.push(m.positions[v]);
                nrm.push(n);
                src.push(v as u32);
                uvs.extend(t);
                cols.extend(k);
                next.push(head[v]);
                head[v] = r;
            }
            corner_vert[c] = r;
        }
        out.bounds = Aabb::from_points(&pos);
        out.positions = pos.into();
        out.normals = nrm.into();
        out.uvs = uvs.into();
        out.colors = cols.into();
        out.vert_source = src.into();
        out.indices = tris.iter().map(|t| t.map(|c| corner_vert[c as usize])).collect();
        out.tri_material = tri_face.iter().map(|f| m.material_of(*f as usize)).collect();
        out.tri_face = tri_face.into();
        out
    }

    /// The same triangles with new source-vertex positions; keeps `topology`. Much cheaper than
    /// `from_mesh`, use it for skinning and shape keys. Hard edges stay hard.
    pub fn with_positions(&self, source_positions: &[Vec3]) -> RenderMesh {
        use rayon::prelude::*;
        let positions: Vec<Vec3> = self.vert_source.par_iter().with_min_len(4096).map(|s| source_positions[*s as usize]).collect();
        let mut n = vec![Vec3::ZERO; positions.len()];
        for t in &self.indices {
            let [a, b, c] = t.map(|i| positions[i as usize]);
            let fnrm = (b - a).cross(c - a);
            for i in t {
                n[*i as usize] += fnrm;
            }
        }
        // Vertices split by a UV seam must still share a normal: average those that had the same one.
        let mut first = vec![u32::MAX; source_positions.len()];
        let mut group = vec![0u32; positions.len()];
        for i in 0..positions.len() {
            let s = self.vert_source[i] as usize;
            let f = first[s];
            if f == u32::MAX {
                first[s] = i as u32;
                group[i] = i as u32;
            } else if self.normals[f as usize].dot(self.normals[i]) > 0.999 {
                group[i] = f;
                let add = n[i];
                n[f as usize] += add;
            } else {
                group[i] = i as u32;
            }
        }
        let normals: Vec<Vec3> = (0..positions.len()).into_par_iter().with_min_len(4096).map(|i| n[group[i] as usize].normalize_or(self.normals[i])).collect();
        RenderMesh { bounds: Aabb::from_points(&positions), positions: positions.into(), normals: normals.into(), ..self.clone() }
    }

    pub fn shared(self) -> Arc<RenderMesh> {
        Arc::new(self)
    }
}

/// Shading normal per corner, honouring flat faces, sharp edges and imported custom normals.
pub fn corner_normals(m: &Mesh) -> Vec<Vec3> {
    let nc = m.corner_count();
    if m.corner_normals.len() == nc && nc > 0 {
        return m.corner_normals.to_vec();
    }
    let fnrm = m.face_normals();
    let mut out = vec![Vec3::Z; nc];
    if m.face_smooth.iter().all(|s| *s == 0) {
        for f in 0..m.face_count() {
            out[m.face_range(f)].fill(fnrm[f]);
        }
        return out;
    }
    if m.face_smooth.iter().all(|s| *s != 0) && m.edge_sharp.iter().all(|s| *s == 0) {
        let vn = m.vert_normals();
        for c in 0..nc {
            out[c] = vn[m.corner_verts[c] as usize];
        }
        return out;
    }
    // general case: corners of a vertex share a normal when connected through smooth edges
    let mut parent: Vec<u32> = (0..nc as u32).collect();
    fn find(p: &mut [u32], mut i: u32) -> u32 {
        while p[i as usize] != i {
            p[i as usize] = p[p[i as usize] as usize];
            i = p[i as usize];
        }
        i
    }
    let mut first = vec![(u32::MAX, 0u32, 0u32); m.edge_count()]; // (vertex a, corner at a, corner at b)
    for f in 0..m.face_count() {
        if !m.is_smooth(f) {
            continue;
        }
        let r = m.face_range(f);
        for c in r.clone() {
            let e = m.corner_edges[c] as usize;
            if m.edge_sharp.get(e).is_some_and(|s| *s != 0) {
                continue;
            }
            let n = if c + 1 == r.end { r.start } else { c + 1 };
            let (v, w) = (c as u32, n as u32);
            let (a, ca, cb) = first[e];
            if a == u32::MAX {
                first[e] = (m.corner_verts[c], v, w);
            } else {
                let (x, y) = if a == m.corner_verts[c] { (v, w) } else { (w, v) };
                let (i, j) = (find(&mut parent, ca), find(&mut parent, x));
                parent[i as usize] = j;
                let (i, j) = (find(&mut parent, cb), find(&mut parent, y));
                parent[i as usize] = j;
            }
        }
    }
    let mut sum = vec![Vec3::ZERO; nc];
    for f in 0..m.face_count() {
        let v = m.face_verts(f);
        let start = m.face_offsets[f];
        for i in 0..v.len() {
            let g = find(&mut parent, start + i as u32);
            sum[g as usize] += fnrm[f] * m.corner_angle(v, i);
        }
    }
    for f in 0..m.face_count() {
        for c in m.face_range(f) {
            out[c] = if m.is_smooth(f) { sum[find(&mut parent, c as u32) as usize].normalize_or(fnrm[f]) } else { fnrm[f] };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cube() -> Mesh {
        let p = (0..8).map(|i| vec3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32) * 2.0 - Vec3::ONE).collect();
        Mesh::from_polygons(p, &[[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]], &[]).unwrap()
    }
    #[test]
    fn flat_cube_splits_smooth_cube_does_not() {
        let mut m = cube();
        let r = RenderMesh::from_mesh(&m);
        assert_eq!((r.positions.len(), r.tri_count()), (24, 12));
        m.set_smooth(true);
        assert_eq!(RenderMesh::from_mesh(&m).positions.len(), 8);
        m.set_smooth_by_angle(0.5);
        assert_eq!(RenderMesh::from_mesh(&m).positions.len(), 24);
    }
    #[test]
    fn one_sharp_edge_loop_makes_two_groups() {
        let mut m = cube();
        m.set_smooth(true);
        // mark the four edges around the top face sharp
        let sharp: Vec<u8> = m.edges.iter().map(|e| (e[0] >= 4 && e[1] >= 4) as u8).collect();
        m.edge_sharp = sharp.into();
        let r = RenderMesh::from_mesh(&m);
        assert_eq!(r.positions.len(), 12); // 4 bottom + 4 top (side normal) + 4 top (cap normal)
    }
    #[test]
    fn moving_vertices_keeps_topology_and_hard_edges() {
        let r = RenderMesh::from_mesh(&cube());
        let moved: Vec<Vec3> = cube().positions.iter().map(|p| *p * vec3(1.0, 1.0, 3.0)).collect();
        let d = r.with_positions(&moved);
        assert_eq!(d.topology, r.topology);
        assert_eq!(d.bounds.max.z, 3.0);
        assert!(d.normals.iter().all(|n| (n.abs().max_element() - 1.0).abs() < 1e-5));
    }
}
