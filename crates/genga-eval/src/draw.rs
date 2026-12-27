//! Polygon mesh -> triangles, split into a part that depends only on how the mesh is connected and a
//! quick part for positions and normals. Meshes that only move share the first part, and with it
//! `RenderMesh::topology`.

use genga_core::*;
use rayon::prelude::*;
use std::sync::Arc;

/// How each render vertex gets its normal.
#[derive(Clone, Copy, PartialEq)]
enum Shade {
    Flat(u32),
    /// index into `fans`
    Smooth(u32),
    /// the mesh's own normal of this corner
    Custom(u32),
}

#[derive(Clone)]
pub(crate) struct DrawTopo {
    /// the polygon data it was made from, to recognise it again
    of: Shape,
    /// positions and normals of the undeformed mesh
    from: Option<(Buf<Vec3>, Buf<Vec3>)>,
    /// corners per triangle
    tris: Buf<[u32; 3]>,
    shade: Buf<Shade>,
    /// corners whose face normals make up a smooth normal: `fan_corners[fan_start[i]..fan_start[i + 1]]`
    fan_start: Buf<u32>,
    fan_corners: Buf<u32>,
    /// everything except positions, normals and bounds
    base: RenderMesh,
}

/// The parts of a mesh that decide its triangles.
#[derive(Clone, PartialEq)]
struct Shape {
    verts: usize,
    offsets: Buf<u32>,
    corners: Buf<u32>,
    smooth: Buf<u8>,
    sharp: Buf<u8>,
    material: Buf<u32>,
    uv: Option<Buf<Vec2>>,
    color: Option<(Domain, Buf<[f32; 4]>)>,
    custom: bool,
}
impl Shape {
    fn of(m: &Mesh) -> Shape {
        Shape {
            verts: m.vert_count(),
            offsets: m.face_offsets.clone(),
            corners: m.corner_verts.clone(),
            smooth: m.face_smooth.clone(),
            sharp: m.edge_sharp.clone(),
            material: m.face_material.clone(),
            uv: m.uv_maps.get(m.active_uv).filter(|u| u.data.len() == m.corner_count() && !u.data.is_empty()).map(|u| u.data.clone()),
            color: m.colors.get(m.active_color).filter(|c| c.data.len() == if c.domain == Domain::Corner { m.corner_count() } else { m.vert_count() } && !c.data.is_empty()).map(|c| (c.domain, c.data.clone())),
            custom: m.corner_normals.len() == m.corner_count() && m.corner_count() > 0,
        }
    }
}

impl DrawTopo {
    /// The table for `m`: one of `known` if it fits, else a new one. `rest`: the mesh `m` was
    /// deformed from, if it only moved. Triangles and split vertices are then taken from there, so
    /// that they are the same in every frame.
    pub fn get<'a>(m: &Mesh, rest: Option<&Mesh>, known: impl IntoIterator<Item = &'a Arc<DrawTopo>>) -> Arc<DrawTopo> {
        let of = Shape::of(m);
        let rest = rest.filter(|r| r.corner_verts.len() == m.corner_verts.len() && r.vert_count() == m.vert_count());
        let from = rest.map(|r| (r.positions.clone(), r.corner_normals.clone()));
        let known: Vec<&Arc<DrawTopo>> = known.into_iter().filter(|t| t.of == of).collect();
        if let Some(t) = known.iter().find(|t| from.is_some() && t.from == from) {
            return (*t).clone();
        }
        let r = rest.unwrap_or(m);
        let (tris, tri_face) = triangles(m, &r.positions);
        // an edited mesh whose vertices only moved
        if let Some(t) = known.iter().find(|t| !of.custom && *t.tris == *tris) {
            return Arc::new(DrawTopo { from, ..(***t).clone() });
        }
        let (nc, nf) = (m.corner_count(), m.face_count());
        let mut corner_face = vec![0u32; nc];
        for f in 0..nf {
            corner_face[m.face_range(f)].fill(f as u32);
        }
        let fans = if of.custom { None } else { fan_of_corner(m) };
        // corners of one vertex that look the same become one render vertex
        let mut head = vec![u32::MAX; m.vert_count()];
        let mut next: Vec<u32> = vec![];
        let mut first: Vec<u32> = vec![]; // a corner of each render vertex
        let mut shade = Vec::with_capacity(m.vert_count());
        let mut corner_vert = vec![0u32; nc];
        let look = |c: usize| {
            if of.custom {
                Shade::Custom(c as u32)
            } else if m.is_smooth(corner_face[c] as usize) {
                Shade::Smooth(fans.as_ref().map_or(m.corner_verts[c], |f| f[c]))
            } else {
                Shade::Flat(corner_face[c])
            }
        };
        let same_look = |a: Shade, b: Shade| match (a, b) {
            (Shade::Custom(a), Shade::Custom(b)) => r.corner_normals.len() == nc && r.corner_normals[a as usize] == r.corner_normals[b as usize],
            _ => a == b,
        };
        for c in 0..nc {
            let v = m.corner_verts[c] as usize;
            let s = look(c);
            let mut i = head[v];
            while i != u32::MAX {
                let o = first[i as usize] as usize;
                if same_look(shade[i as usize], s) && of.uv.as_ref().is_none_or(|u| u[o] == u[c]) && of.color.as_ref().is_none_or(|(d, k)| *d != Domain::Corner || k[o] == k[c]) {
                    break;
                }
                i = next[i as usize];
            }
            if i == u32::MAX {
                i = first.len() as u32;
                first.push(c as u32);
                shade.push(s);
                next.push(head[v]);
                head[v] = i;
            }
            corner_vert[c] = i;
        }
        // which corners add up to which smooth normal
        let (mut fan_start, mut fan_corners) = (vec![], vec![]);
        if shade.iter().any(|s| matches!(s, Shade::Smooth(_))) {
            let of_corner = |c: usize| fans.as_ref().map_or(m.corner_verts[c], |f| f[c]) as usize;
            let n = if fans.is_some() { nc } else { m.vert_count() };
            fan_start = vec![0u32; n + 1];
            // in a mesh with mixed faces flat ones count only where nothing else decides (whole-vertex fans)
            let counts = |c: usize| fans.is_none() || m.is_smooth(corner_face[c] as usize);
            for c in (0..nc).filter(|c| counts(*c)) {
                fan_start[of_corner(c) + 1] += 1;
            }
            for i in 0..n {
                fan_start[i + 1] += fan_start[i];
            }
            let mut at = fan_start.clone();
            fan_corners = vec![0u32; fan_start[n] as usize];
            for c in (0..nc).filter(|c| counts(*c)) {
                let k = &mut at[of_corner(c)];
                fan_corners[*k as usize] = c as u32;
                *k += 1;
            }
        }
        let vert_source: Vec<u32> = first.iter().map(|c| m.corner_verts[*c as usize]).collect();
        let base = RenderMesh {
            uvs: of.uv.as_ref().map(|u| first.iter().map(|c| u[*c as usize]).collect()).unwrap_or_default(),
            colors: of.color.as_ref().map(|(d, k)| if *d == Domain::Corner { first.iter().map(|c| k[*c as usize]).collect() } else { vert_source.iter().map(|v| k[*v as usize]).collect() }).unwrap_or_default(),
            indices: tris.iter().map(|t| t.map(|c| corner_vert[c as usize])).collect(),
            tri_material: tri_face.iter().map(|f| m.material_of(*f as usize)).collect(),
            tri_face: tri_face.into(),
            vert_source: vert_source.into(),
            topology: RenderMesh::new_topology_id(),
            ..Default::default()
        };
        Arc::new(DrawTopo { of, from, tris: tris.into(), shade: shade.into(), fan_start: fan_start.into(), fan_corners: fan_corners.into(), base })
    }

    /// Triangles for a mesh this fits.
    pub fn fill(&self, m: &Mesh) -> RenderMesh {
        let normals: Vec<Vec3> = if self.of.custom {
            self.shade.par_iter().with_min_len(2048).map(|s| if let Shade::Custom(c) = s { m.corner_normals[*c as usize] } else { Vec3::Z }).collect()
        } else {
            let faces = m.face_normals();
            // each corner's share in a smooth normal: the face's, as strong as the angle there is wide
            let mut share = vec![Vec3::ZERO; if self.fan_corners.is_empty() { 0 } else { m.corner_count() }];
            if !share.is_empty() {
                const FACES: usize = 2048;
                let mut parts = vec![];
                let (mut rest, mut from) = (&mut share[..], 0);
                for f in (0..m.face_count()).step_by(FACES) {
                    let end = m.face_offsets[(f + FACES).min(m.face_count())] as usize;
                    let (a, b) = rest.split_at_mut(end - from);
                    parts.push((f, a));
                    (rest, from) = (b, end);
                }
                parts.into_par_iter().for_each(|(f, mut out)| {
                    for f in f..(f + FACES).min(m.face_count()) {
                        let (a, b) = out.split_at_mut(m.face_verts(f).len());
                        corner_shares(m, f, faces[f], a);
                        out = b;
                    }
                });
            }
            let fan = |i: u32| self.fan_corners[self.fan_start[i as usize] as usize..self.fan_start[i as usize + 1] as usize].iter().fold(Vec3::ZERO, |n, c| n + share[*c as usize]);
            self.shade
                .par_iter()
                .with_min_len(4096)
                .enumerate()
                .map(|(i, s)| match s {
                    Shade::Flat(f) => faces[*f as usize],
                    Shade::Smooth(g) => fan(*g).try_normalize().unwrap_or_else(|| m.positions[self.base.vert_source[i] as usize].normalize_or(Vec3::Z)),
                    Shade::Custom(_) => Vec3::Z,
                })
                .collect()
        };
        let positions: Vec<Vec3> = self.base.vert_source.par_iter().with_min_len(8192).map(|v| m.positions[*v as usize]).collect();
        let bounds = positions.par_chunks(8192).map(|c| Aabb::from_points(c)).reduce(|| Aabb::EMPTY, |a, b| a.union(&b));
        RenderMesh { positions: positions.into(), normals: normals.into(), bounds, ..self.base.clone() }
    }
}

/// The face normal times the angle, for each corner of a face.
fn corner_shares(m: &Mesh, face: usize, normal: Vec3, out: &mut [Vec3]) {
    let v = m.face_verts(face);
    let (n, at) = (v.len(), |i: usize| Vec3A::from(m.positions[v[i] as usize]));
    let normal = Vec3A::from(normal);
    let mut here = at(0);
    let first = (here - at(n - 1)).normalize_or_zero();
    let mut into = first;
    for i in 0..n {
        let next = at((i + 1) % n);
        let along = if i + 1 == n { first } else { (next - here).normalize_or_zero() };
        // the angle between the edge back and the edge on
        out[i] = (normal * arc_cos(-into.dot(along))).into();
        (here, into) = (next, along);
    }
}
/// `acos` to within 3e-7, several times faster.
fn arc_cos(x: f32) -> f32 {
    let a = x.abs().min(1.0);
    let p = [0.006_670_09, -0.017_088_126, 0.030_891_88, -0.050_174_305, 0.088_978_99, -0.214_598_8, 1.570_796_3].iter().fold(-0.001_262_491_1, |s, k| s * a + k);
    let y = (1.0 - a).sqrt() * p;
    if x < 0.0 { std::f32::consts::PI - y } else { y }
}

/// Per corner, which group of corners it shares a normal with. `None`: everything is smooth, so the
/// group is the vertex.
fn fan_of_corner(m: &Mesh) -> Option<Vec<u32>> {
    if m.edge_sharp.iter().all(|s| *s == 0) && m.face_smooth.iter().all(|s| *s != 0) {
        return None;
    }
    let nc = m.corner_count();
    let mut parent: Vec<u32> = (0..nc as u32).collect();
    fn find(p: &mut [u32], mut i: u32) -> u32 {
        while p[i as usize] != i {
            p[i as usize] = p[p[i as usize] as usize];
            i = p[i as usize];
        }
        i
    }
    // per edge: the first smooth face that uses it (start vertex, corner there, corner at the other end)
    let mut seen = vec![(u32::MAX, 0u32, 0u32); m.edge_count()];
    for f in (0..m.face_count()).filter(|f| m.is_smooth(*f)) {
        let r = m.face_range(f);
        for c in r.clone() {
            let e = m.corner_edges[c] as usize;
            if m.edge_sharp.get(e).is_some_and(|s| *s != 0) {
                continue;
            }
            let n = if c + 1 == r.end { r.start } else { c + 1 };
            let (a, ca, cb) = seen[e];
            if a == u32::MAX {
                seen[e] = (m.corner_verts[c], c as u32, n as u32);
                continue;
            }
            let (x, y) = if a == m.corner_verts[c] { (c, n) } else { (n, c) };
            for (p, q) in [(ca, x), (cb, y)] {
                let (i, j) = (find(&mut parent, p), find(&mut parent, q as u32));
                parent[i.max(j) as usize] = i.min(j);
            }
        }
    }
    Some((0..nc as u32).map(|c| find(&mut parent, c)).collect())
}

/// Corner indices per triangle and the face each came from.
fn triangles(m: &Mesh, p: &[Vec3]) -> (Vec<[u32; 3]>, Vec<u32>) {
    let nf = m.face_count();
    let chunk = 4096;
    let parts: Vec<(Vec<[u32; 3]>, Vec<u32>)> = (0..nf.div_ceil(chunk))
        .into_par_iter()
        .map(|k| {
            let (mut t, mut of) = (Vec::with_capacity(chunk * 2), Vec::with_capacity(chunk * 2));
            for f in k * chunk..((k + 1) * chunk).min(nf) {
                let r = m.face_range(f);
                let s = r.start as u32;
                let n = r.len();
                let at = |c: u32| p.get(m.corner_verts[c as usize] as usize).copied().unwrap_or_default();
                match n {
                    3 => t.push([s, s + 1, s + 2]),
                    4 => {
                        let [a, b, c, d] = [at(s), at(s + 1), at(s + 2), at(s + 3)];
                        // the other diagonal only where this one would fold the face over
                        let folds = (b - a).cross(c - a).dot((c - a).cross(d - a)) < 0.0;
                        if folds { t.extend([[s, s + 1, s + 3], [s + 1, s + 2, s + 3]]) } else { t.extend([[s, s + 1, s + 2], [s, s + 2, s + 3]]) }
                    }
                    _ => ears(s, &(0..n as u32).map(|i| at(s + i)).collect::<Vec<_>>(), &mut t),
                }
                of.resize(t.len(), f as u32);
            }
            (t, of)
        })
        .collect();
    let (mut tris, mut of) = (Vec::with_capacity(m.tri_count()), Vec::with_capacity(m.tri_count()));
    for (a, b) in parts {
        tris.extend(a);
        of.extend(b);
    }
    (tris, of)
}
/// Triangulate one polygon: a fan when it is convex, ear clipping otherwise.
fn ears(start: u32, p: &[Vec3], out: &mut Vec<[u32; 3]>) {
    let n = p.len();
    let normal = (0..n).map(|i| p[i].cross(p[(i + 1) % n])).fold(Vec3::ZERO, |a, b| a + b);
    let turn = |a: usize, b: usize, c: usize| (p[b] - p[a]).cross(p[c] - p[b]).dot(normal);
    if (0..n).all(|i| turn(i, (i + 1) % n, (i + 2) % n) >= 0.0) && (1..n - 1).all(|i| turn(0, i, i + 1) >= 0.0) {
        out.extend((1..n as u32 - 1).map(|i| [start, start + i, start + i + 1]));
        return;
    }
    let mut left: Vec<usize> = (0..n).collect();
    while left.len() > 3 {
        let k = left.len();
        let ear = (0..k).find(|i| {
            let (a, b, c) = (left[(i + k - 1) % k], left[*i], left[(i + 1) % k]);
            turn(a, b, c) > 0.0
                && !left.iter().any(|q| {
                    *q != a && *q != b && *q != c && {
                        let side = |u: usize, v: usize| (p[v] - p[u]).cross(p[*q] - p[u]).dot(normal) >= 0.0;
                        side(a, b) && side(b, c) && side(c, a) && p[*q] != p[a] && p[*q] != p[b] && p[*q] != p[c]
                    }
                })
        });
        let i = ear.unwrap_or(0);
        out.push([left[(i + k - 1) % k], left[i], left[(i + 1) % k]].map(|x| start + x as u32));
        left.remove(i);
    }
    out.push([left[0], left[1], left[2]].map(|x| start + x as u32));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same_as_core(m: &Mesh) {
        let a = DrawTopo::get(m, None, []).fill(m);
        let b = RenderMesh::from_mesh(m);
        assert_eq!(a.tri_count(), b.tri_count());
        // the same normals around every vertex
        let key = |r: &RenderMesh| {
            let mut v: Vec<(u32, [i32; 3])> = r.vert_source.iter().zip(&r.normals).map(|(s, n)| (*s, (*n * 100.0).round().as_ivec3().to_array())).collect();
            v.sort();
            v.dedup();
            v
        };
        assert_eq!(key(&a), key(&b));
    }
    #[test]
    fn shading_agrees_with_the_core_conversion() {
        for p in [Primitive::Cube { size: 2.0 }, Primitive::Monkey, Primitive::IcoSphere { subdivisions: 2, radius: 1.0 }, Primitive::Cone { vertices: 7, radius1: 1.0, radius2: 0.0, depth: 2.0 }] {
            let mut m = p.build();
            same_as_core(&m);
            m.set_smooth_by_angle(0.6);
            same_as_core(&m);
            m.set_smooth(true);
            same_as_core(&m);
        }
    }
    #[test]
    fn flat_neighbours_never_share_a_vertex() {
        // two coplanar flat faces: when one of them tilts later, the edge must become visible
        let m = Primitive::Grid { x_subdivisions: 2, y_subdivisions: 1, size: 2.0 }.build();
        let t = DrawTopo::get(&m, Some(&m), []);
        let r = t.fill(&m);
        assert_eq!(r.positions.len(), 8);
        let mut bent = m.clone();
        bent.positions = m.positions.iter().map(|p| if p.x > 0.5 { *p + Vec3::Z } else { *p }).collect::<Vec<_>>().into();
        let u = DrawTopo::get(&bent, Some(&m), [&t]);
        assert!(Arc::ptr_eq(&t, &u));
        let b = u.fill(&bent);
        assert_eq!(b.topology, r.topology);
        let mut normals: Vec<String> = b.normals.iter().map(|n| format!("{n:.3}")).collect();
        normals.sort();
        normals.dedup();
        assert_eq!(normals.len(), 2);
    }
    #[test]
    fn concave_and_folding_faces() {
        // an L, and an arrow head
        let l: Vec<Vec3> = [[0., 0.], [2., 0.], [2., 1.], [1., 1.], [1., 2.], [0., 2.]].map(|[x, y]| vec3(x, y, 0.0)).to_vec();
        let q: Vec<Vec3> = [[0., 0.], [2., -1.], [0., 3.], [-2., -1.]].map(|[x, y]| vec3(x, y, 0.0)).to_vec();
        for (p, area) in [(l, 3.0), (q, 6.0)] {
            let n = p.len() as u32;
            let m = Mesh::from_polygons(p, &[(0..n).collect::<Vec<_>>()], &[]).unwrap();
            let r = DrawTopo::get(&m, None, []).fill(&m);
            let areas: Vec<f32> = r.indices.iter().map(|t| { let [a, b, c] = t.map(|i| r.positions[i as usize]); (b - a).cross(c - a).z * 0.5 }).collect();
            assert!(areas.iter().all(|a| *a > 0.0), "{areas:?}");
            assert!((areas.iter().sum::<f32>() - area).abs() < 1e-5, "{areas:?}");
        }
    }
    #[test]
    fn empty_and_broken_meshes() {
        assert_eq!(DrawTopo::get(&Mesh::default(), None, []).fill(&Mesh::default()).tri_count(), 0);
        let m = Mesh::from_polygons(vec![Vec3::ZERO; 5], &[[0u32, 1, 2, 3, 4]], &[]).unwrap();
        assert_eq!(DrawTopo::get(&m, None, []).fill(&m).tri_count(), 3);
    }
}
