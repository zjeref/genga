//! Parts of a mesh that touch nothing else: how many there are, and short bars that join them.

use crate::{
    bvh::MeshBvh,
    join::{Part, join},
    topo::{Union, vert_islands},
};
use genga_core::*;
use rayon::prelude::*;

struct Island {
    faces: Vec<u32>,
    mesh: Mesh,
    tree: MeshBvh,
    bounds: Aabb,
}
impl Island {
    fn new(m: &Mesh, faces: Vec<u32>) -> Island {
        let mut at = std::collections::HashMap::new();
        let mut pos = vec![];
        let list: Vec<Vec<u32>> = faces
            .iter()
            .map(|f| m.face_verts(*f as usize).iter().map(|v| *at.entry(*v).or_insert_with(|| { pos.push(m.positions[*v as usize]); pos.len() as u32 - 1 })).collect())
            .collect();
        let bounds = Aabb::from_points(&pos);
        let mesh = Mesh::from_polygons(pos, &list, &[]).unwrap_or_default();
        Island { faces, tree: MeshBvh::new(&mesh), mesh, bounds }
    }
    fn touches(&self, o: &Island, gap: f32) -> bool {
        let far = Vec3::splat(gap);
        if (self.bounds.min - far).cmpgt(o.bounds.max).any() || (o.bounds.min - far).cmpgt(self.bounds.max).any() {
            return false;
        }
        [(self, o), (o, self)].into_iter().any(|(a, b)| {
            let p = &a.mesh.positions;
            p.iter().any(|p| b.tree.nearest(*p, gap).is_some())
                || a.mesh.edges.iter().any(|e| { let (s, t) = (p[e[0] as usize], p[e[1] as usize]); s != t && b.tree.ray(s, t - s, 1.0).is_some() })
                || b.tree.contains(p[0])
        })
    }
}
/// Loose pieces that touch, or come closer than `gap`, belong together. The faces of each such part, the one
/// with the largest box first.
pub fn parts(m: &Mesh, gap: f32) -> Vec<Vec<u32>> {
    let (of, n) = vert_islands(m);
    let mut faces: Vec<Vec<u32>> = vec![vec![]; n];
    (0..m.face_count()).for_each(|f| faces[of[m.face_verts(f)[0] as usize] as usize].push(f as u32));
    faces.retain(|f| !f.is_empty());
    let all: Vec<Island> = faces.into_par_iter().map(|f| Island::new(m, f)).collect();
    let near: Vec<(u32, u32)> = (0..all.len()).into_par_iter().flat_map_iter(|i| (i + 1..all.len()).map(move |j| (i, j))).filter(|(i, j)| all[*i].touches(&all[*j], gap)).map(|(i, j)| (i as u32, j as u32)).collect();
    let mut u = Union::new(all.len());
    near.into_iter().for_each(|(a, b)| _ = u.join(a, b));
    let (group, n) = u.groups();
    let mut out: Vec<(Vec<u32>, Aabb)> = vec![(vec![], Aabb::EMPTY); n];
    for (i, g) in all.into_iter().zip(group) {
        let o = &mut out[g as usize];
        o.0.extend(i.faces);
        o.1 = o.1.union(&i.bounds);
    }
    out.sort_by(|a, b| b.1.size().length().total_cmp(&a.1.size().length()));
    out.into_iter().map(|x| x.0).collect()
}
/// Join parts that float with a bar across the narrowest place, about as thick as what it holds on to, until
/// `keep` of them are left. Gives the width of every gap that was closed.
pub fn join_parts(m: &Mesh, gap: f32, keep: usize) -> (Mesh, Vec<f32>) {
    let mut m = m.clone();
    let mut done = vec![];
    while done.len() < 32 {
        let groups = parts(&m, gap);
        if groups.len() < 2 || groups.len() <= keep {
            break;
        }
        let all: Vec<Island> = groups.into_iter().map(|f| Island::new(&m, f)).collect();
        // the two closest places of the largest part and any other one
        let best = all[1..]
            .iter()
            .filter_map(|o| {
                let from = |a: &Island, b: &Island| a.mesh.positions.iter().filter_map(|p| b.tree.nearest(*p, f32::MAX).map(|h| (h.distance, *p, h.position))).min_by(|x, y| x.0.total_cmp(&y.0));
                let (a, b) = (from(&all[0], o)?, from(o, &all[0])?);
                Some(if a.0 <= b.0 { (a.0, a.1, a.2, o) } else { (b.0, b.2, b.1, o) })
            })
            .min_by(|x, y| x.0.total_cmp(&y.0));
        let Some((wide, p, q, other)) = best else { break };
        let size = m.bounds().size().length();
        let dir = (q - p).normalize_or(Vec3::Z);
        let thick = |i: &Island, at: Vec3| {
            let mut r: Vec<f32> = i.mesh.positions.iter().filter(|x| x.distance(at) < (wide * 2.0).max(size * 0.05)).map(|x| (*x - at).reject_from_normalized(dir).length()).collect();
            r.sort_by(f32::total_cmp);
            r.get(r.len() / 2).copied().unwrap_or(0.0)
        };
        let r = thick(&all[0], p).min(thick(other, q)).clamp(size * 0.004, size * 0.03);
        let (u, v) = { let u = dir.any_orthonormal_vector(); (u, dir.cross(u)) };
        let ring = |c: Vec3| (0..8).map(move |k| { let (s, t) = (k as f32 * std::f32::consts::FRAC_PI_4).sin_cos(); c + (u * t + v * s) * r });
        let pos: Vec<Vec3> = ring(p - dir * r).chain(ring(q + dir * r)).collect();
        let mut list: Vec<Vec<u32>> = (0..8u32).map(|k| vec![k, (k + 1) % 8, 8 + (k + 1) % 8, 8 + k]).collect();
        list.extend([(0..8).rev().collect(), (8..16).collect()]);
        let Ok(mut bar) = Mesh::from_polygons(pos, &list, &[]) else { break };
        // it has the colour of the place where it starts
        if let Some(h) = MeshBvh::new(&m).nearest(p, f32::MAX) {
            let c = m.face_range(h.face as usize).min_by(|a, b| { let d = |c: usize| m.positions[m.corner_verts[c] as usize].distance(p); d(*a).total_cmp(&d(*b)) }).unwrap();
            for map in &m.uv_maps {
                let uv = vec![map.data[c]; bar.corner_count()];
                crate::uv::set_uv(&mut bar, Some(&map.name), uv);
            }
        }
        bar.set_smooth(true);
        m = join(&[Part { mesh: &m, transform: Affine3A::IDENTITY, materials: None }, Part { mesh: &bar, transform: Affine3A::IDENTITY, materials: None }]);
        done.push(wide);
    }
    (m, done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxes(list: &[(Vec3, Vec3)]) -> Mesh {
        let cube = Primitive::Cube { size: 1.0 }.build();
        join(&list.iter().map(|(at, size)| Part { mesh: &cube, transform: Affine3A::from_scale_rotation_translation(*size, Quat::IDENTITY, *at), materials: None }).collect::<Vec<_>>())
    }
    #[test]
    fn what_touches_belongs_together() {
        // a leg that ends inside a table top, its corners far from every face of it
        let table = boxes(&[(vec3(0.0, 0.0, 1.0), vec3(1.0, 1.0, 0.1)), (vec3(0.3, 0.3, 0.5), vec3(0.1, 0.1, 1.0))]);
        assert_eq!(parts(&table, 0.004).len(), 1);
        let apart = boxes(&[(vec3(0.0, 0.0, 1.0), vec3(1.0, 1.0, 0.1)), (vec3(0.3, 0.3, 0.44), vec3(0.1, 0.1, 0.96))]);
        assert_eq!(parts(&apart, 0.004).len(), 2);
        assert_eq!(parts(&apart, 0.05).len(), 1);
    }
    #[test]
    fn a_floating_head_is_joined() {
        // head, handle 3 cm below, and a knob beside
        let m = boxes(&[(vec3(0.0, 0.0, 1.0), vec3(0.3, 0.2, 0.2)), (vec3(0.0, 0.0, 0.47), vec3(0.05, 0.05, 0.8)), (vec3(0.0, 0.0, 0.03), vec3(0.08, 0.08, 0.04))]);
        let (new, gaps) = join_parts(&m, 0.004, 1);
        new.validate().unwrap();
        assert_eq!((parts(&m, 0.004).len(), parts(&new, 0.004).len(), gaps.len()), (3, 1, 2));
        assert!(gaps.iter().all(|g| (0.015..0.035).contains(g)), "{gaps:?}");
        assert!((new.bounds().size() - m.bounds().size()).length() < 1e-4);
    }
}
