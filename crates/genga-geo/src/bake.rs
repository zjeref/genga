//! From one surface to the texture of another: which place every pixel of a UV layout is, and what
//! lies there on the other surface.

use crate::{bvh::MeshBvh, topo::NONE};
use genga_core::*;
use rayon::prelude::*;

/// The triangle at every pixel of a texture.
pub struct Layout<'a> {
    pub mesh: &'a RenderMesh,
    pub size: u32,
    /// per pixel, first row at the bottom (v = 0); `u32::MAX`: no triangle there
    pub tri: Vec<u32>,
}
/// One pixel on the surface. `tangent` and `bitangent` are the axes of a normal map there.
#[derive(Clone, Copy, Debug)]
pub struct Texel {
    pub tri: u32,
    pub weights: Vec3,
    pub position: Vec3,
    pub normal: Vec3,
    pub tangent: Vec3,
    pub bitangent: Vec3,
}
impl<'a> Layout<'a> {
    pub fn new(mesh: &'a RenderMesh, size: u32) -> Layout<'a> {
        let n = size as usize;
        let mut tri = vec![NONE; n * n];
        const BAND: usize = 32;
        let place = |t: &[u32; 3]| t.map(|v| mesh.uvs[v as usize] * size as f32 - Vec2::splat(0.5));
        let mut bands: Vec<Vec<u32>> = vec![vec![]; n.div_ceil(BAND)];
        if !mesh.uvs.is_empty() {
            for (i, t) in mesh.indices.iter().enumerate() {
                let p = place(t);
                if !p.iter().all(|p| p.is_finite()) {
                    continue;
                }
                let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
                let (a, b) = (lo.y.ceil().max(0.0) as usize, hi.y.floor().min(size as f32 - 1.0));
                if b >= 0.0 && hi.x >= 0.0 && lo.x < size as f32 {
                    for l in bands.iter_mut().take(b as usize / BAND + 1).skip(a / BAND) {
                        l.push(i as u32);
                    }
                }
            }
        }
        tri.par_chunks_mut(n * BAND).zip(&bands).enumerate().for_each(|(k, (rows, list))| {
            let first = k * BAND;
            for i in list {
                let p = place(&mesh.indices[*i as usize]);
                let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
                let area = (p[1] - p[0]).perp_dot(p[2] - p[0]);
                if area == 0.0 {
                    continue;
                }
                for y in (lo.y.ceil().max(first as f32) as usize)..=(hi.y.floor().max(-1.0) as isize).min((first + rows.len() / n) as isize - 1).max(-1) as usize {
                    if y >= first + rows.len() / n {
                        break;
                    }
                    for x in (lo.x.ceil().max(0.0) as usize)..(hi.x.floor() as isize + 1).clamp(0, n as isize) as usize {
                        let q = vec2(x as f32, y as f32);
                        let w = |a: Vec2, b: Vec2| (b - a).perp_dot(q - a) / area;
                        if w(p[1], p[2]) >= -1e-4 && w(p[2], p[0]) >= -1e-4 && w(p[0], p[1]) >= -1e-4 {
                            rows[(y - first) * n + x] = *i;
                        }
                    }
                }
            }
        });
        Layout { mesh, size, tri }
    }
    /// What lies under a pixel; `offset` moves the place inside it, -0.5 to 0.5.
    pub fn texel(&self, pixel: usize, offset: Vec2) -> Option<Texel> {
        let i = self.tri[pixel];
        if i == NONE {
            return None;
        }
        let m = self.mesh;
        let t = m.indices[i as usize];
        let uv = t.map(|v| m.uvs[v as usize]);
        let q = (vec2((pixel % self.size as usize) as f32, (pixel / self.size as usize) as f32) + Vec2::splat(0.5) + offset) / self.size as f32;
        let (a, b) = (uv[1] - uv[0], uv[2] - uv[0]);
        let det = a.perp_dot(b);
        let w1 = (q - uv[0]).perp_dot(b) / det;
        let w2 = a.perp_dot(q - uv[0]) / det;
        let w = vec3(1.0 - w1 - w2, w1, w2);
        let mix = |b: &Buf<Vec3>| b[t[0] as usize] * w.x + b[t[1] as usize] * w.y + b[t[2] as usize] * w.z;
        let p = t.map(|v| m.positions[v as usize]);
        let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
        let normal = mix(&m.normals).normalize_or(e1.cross(e2).normalize_or(Vec3::Z));
        // the same frame as the renderer's
        let du = (e1 * b.y - e2 * a.y) * det.signum();
        let tangent = (du - normal * normal.dot(du)).normalize_or(normal.any_orthonormal_vector());
        Some(Texel { tri: i, weights: w, position: mix(&m.positions), normal, tangent, bitangent: normal.cross(tangent) * det.signum() })
    }
}

/// The surface that is read.
pub struct Origin<'a> {
    pub mesh: &'a RenderMesh,
    tree: MeshBvh,
}
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub tri: u32,
    pub weights: Vec3,
    pub position: Vec3,
    /// smooth normal
    pub normal: Vec3,
    pub distance: f32,
}
impl<'a> Origin<'a> {
    pub fn new(mesh: &'a RenderMesh) -> Origin<'a> {
        let tris: Vec<u32> = mesh.indices.iter().flatten().copied().collect();
        let shape = Mesh { positions: mesh.positions.clone(), face_offsets: (0..=mesh.indices.len() as u32).map(|i| i * 3).collect(), corner_verts: tris.into(), ..Default::default() };
        Origin { mesh, tree: MeshBvh::new(&shape) }
    }
    fn found(&self, tri: u32, p: Vec3) -> Found {
        let t = self.mesh.indices[tri as usize];
        let [a, b, c] = t.map(|v| self.mesh.positions[v as usize]);
        let (e1, e2, q) = (b - a, c - a, p - a);
        let (d11, d12, d22, q1, q2) = (e1.dot(e1), e1.dot(e2), e2.dot(e2), q.dot(e1), q.dot(e2));
        let det = d11 * d22 - d12 * d12;
        let w = if det.abs() < 1e-30 { Vec3::splat(1.0 / 3.0) } else { let (x, y) = ((d22 * q1 - d12 * q2) / det, (d11 * q2 - d12 * q1) / det); vec3(1.0 - x - y, x, y).clamp(Vec3::ZERO, Vec3::ONE) };
        let n = self.mesh.normals[t[0] as usize] * w.x + self.mesh.normals[t[1] as usize] * w.y + self.mesh.normals[t[2] as usize] * w.z;
        Found { tri, weights: w / w.element_sum().max(1e-6), position: p, normal: n.normalize_or(e1.cross(e2).normalize_or(Vec3::Z)), distance: 0.0 }
    }
    /// The place that belongs to a point near the surface: straight up or down along its normal, or
    /// else the nearest that looks the same way. At most `reach` away.
    pub fn at(&self, p: Vec3, n: Vec3, reach: f32) -> Option<Found> {
        let back = reach * 1e-4;
        let along = |d: Vec3| {
            // through the back sides of thin walls to the side that is meant
            let mut from = -back;
            for _ in 0..4 {
                let h = self.tree.ray(p + d * from, d, reach - from)?;
                if h.normal.dot(n) > 0.0 {
                    return Some(h);
                }
                from += h.distance + back;
            }
            None
        };
        let hit = match (along(n), along(-n)) {
            (Some(a), Some(b)) => Some(if a.position.distance(p) <= b.position.distance(p) { a } else { b }),
            (a, b) => a.or(b),
        };
        // a ray may miss a rim or run far along a wall: the nearest place decides then
        let near = self.tree.nearest(p, reach);
        let hit = match (hit, near) {
            (Some(h), Some(q)) if q.normal.dot(n) > 0.2 && h.position.distance(p) > q.distance * 3.0 + back => Some(q),
            (None, Some(q)) => Some(q),
            (h, _) => h,
        }?;
        Some(Found { distance: hit.position.distance(p), ..self.found(hit.face, hit.position) })
    }
    /// What lies on top of a place, at most `height` above it, of the triangles that are `wanted`.
    pub fn over(&self, p: Vec3, n: Vec3, height: f32, wanted: impl Fn(u32) -> bool) -> Option<Found> {
        let (mut from, end) = (p + n * height, height * 1e-4);
        for _ in 0..8 {
            let left = (from - p).dot(n) - end;
            if left <= 0.0 { return None }
            let h = self.tree.ray(from, -n, left)?;
            if h.normal.dot(n) > 0.0 && wanted(h.face) {
                return Some(Found { distance: h.position.distance(p), ..self.found(h.face, h.position) });
            }
            from = h.position - n * height * 1e-3;
        }
        None
    }
    /// Is something in the way?
    pub fn blocked(&self, from: Vec3, dir: Vec3, far: f32) -> bool {
        self.tree.ray(from, dir, far).is_some()
    }
    /// The first triangle in the way.
    pub fn hit(&self, from: Vec3, dir: Vec3, far: f32) -> Option<u32> {
        self.tree.ray(from, dir, far).map(|h| h.face)
    }
    /// How much of the sky a place sees: 1 is open, 0 is closed in.
    pub fn openness(&self, p: Vec3, n: Vec3, far: f32, rays: u32, rng: &mut Rng) -> f32 {
        openness(p, n, far, rays, rng, |from, dir| self.blocked(from, dir, far))
    }
    pub fn is_empty(&self) -> bool {
        self.tree.is_empty()
    }
}

/// Part of the rays over the half sphere around `n` that are not `blocked`, more of them where light counts more.
pub fn openness(p: Vec3, n: Vec3, far: f32, rays: u32, rng: &mut Rng, blocked: impl Fn(Vec3, Vec3) -> bool) -> f32 {
    let (x, y) = n.any_orthonormal_pair();
    let from = p + n * far * 1e-3;
    let turn = rng.f32();
    let hits = (0..rays)
        .filter(|i| {
            let (u, v) = ((*i as f32 + 0.5) / rays as f32, (*i as f32 * 0.618_034 + turn).fract() * std::f32::consts::TAU);
            let r = u.sqrt();
            blocked(from, x * (r * v.cos()) + y * (r * v.sin()) + n * (1.0 - u).sqrt())
        })
        .count();
    1.0 - hits as f32 / rays.max(1) as f32
}

/// So many pixels around an island are of its own colour, unless the next island is nearer than twice that.
const OWN: usize = 12;
/// Fill the gaps between the islands of a texture with the colours next to them, so that smaller
/// versions of it do not bleed. `alpha` 0 marks a gap; it stays 0.
pub fn spread(pixels: &mut [Vec4], size: usize) {
    // each island first grows by itself, pixel by pixel: the coarse versions below know nothing of who is nearer, and a
    // light neighbour would show as a hairline along the seams of a dark island
    let mut full: Vec<Vec4> = pixels.iter().map(|p| p.truncate().extend(1.0) * if p.w > 0.0 { 1.0 } else { 0.0 }).collect();
    let mut gaps: Vec<u32> = (0..full.len() as u32).filter(|i| full[*i as usize].w == 0.0).collect();
    for _ in 0..OWN {
        let new: Vec<(u32, Vec4)> = gaps.par_iter().with_min_len(1024).filter_map(|i| {
            let (x, y) = (*i as usize % size, *i as usize / size);
            let s: Vec4 = (y.saturating_sub(1)..(y + 2).min(size)).flat_map(|y| (x.saturating_sub(1)..(x + 2).min(size)).map(move |x| y * size + x)).map(|k| full[k]).sum();
            (s.w > 0.0).then(|| (*i, s / s.w))
        }).collect();
        if new.is_empty() { break }
        new.iter().for_each(|(i, v)| full[*i as usize] = *v);
        gaps.retain(|i| full[*i as usize].w == 0.0);
    }
    // the rest: halve until everything is covered, then fill from the coarse ones
    let mut levels: Vec<(usize, Vec<Vec4>)> = vec![(size, full)];
    while levels.last().is_some_and(|l| l.0 > 1) {
        let (n, l) = levels.last().unwrap();
        let (n, h) = (*n, n.div_ceil(2));
        let next = (0..h * h)
            .into_par_iter()
            .with_min_len(1024)
            .map(|i| {
                let (x, y) = (i % h * 2, i / h * 2);
                let s: Vec4 = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().filter(|(a, b)| x + a < n && y + b < n).map(|(a, b)| l[(y + b) * n + x + a]).sum();
                if s.w > 0.0 { s / s.w } else { Vec4::ZERO }
            })
            .collect();
        levels.push((h, next));
    }
    for i in (0..levels.len() - 1).rev() {
        let (a, b) = levels.split_at_mut(i + 1);
        let ((n, fine), (h, coarse)) = (&mut a[i], &b[0]);
        fine.par_iter_mut().enumerate().for_each(|(i, p)| {
            if p.w == 0.0 {
                // between the four nearest
                let q = (vec2((i % *n) as f32, (i / *n) as f32) - Vec2::splat(0.5)) * 0.5;
                let (f, t) = (q.floor(), q - q.floor());
                let at = |x: f32, y: f32| coarse[(y.clamp(0.0, *h as f32 - 1.0) as usize) * h + x.clamp(0.0, *h as f32 - 1.0) as usize];
                *p = at(f.x, f.y).lerp(at(f.x + 1.0, f.y), t.x).lerp(at(f.x, f.y + 1.0).lerp(at(f.x + 1.0, f.y + 1.0), t.x), t.y);
            }
        });
    }
    pixels.par_iter_mut().zip(&levels[0].1).for_each(|(p, f)| if p.w <= 0.0 { *p = f.truncate().extend(0.0) });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ball(radius: f32) -> Mesh {
        let mut m = Primitive::from_name("ico_sphere").unwrap().build();
        let r = m.positions[0].length();
        m.positions = m.positions.iter().map(|p| *p * radius / r).collect();
        m.set_smooth(true);
        m
    }
    #[test]
    fn every_pixel_finds_its_place() {
        let mut m = Primitive::from_name("cube").unwrap().build();
        let t = crate::topo::Topo::new(&m);
        let mut uv = vec![Vec2::ZERO; m.corner_count()];
        crate::uv::project_smart(&t, &mut uv, None, 1.0, Vec3::ONE);
        crate::uv::set_uv(&mut m, None, uv);
        let r = RenderMesh::from_mesh(&m);
        let l = Layout::new(&r, 256);
        let used = l.tri.iter().filter(|t| **t != NONE).count() as f32 / 65536.0;
        assert!(used > 0.4, "{used}");
        for i in (0..65536).step_by(97) {
            let Some(t) = l.texel(i, Vec2::ZERO) else { continue };
            // on the cube, with a frame that belongs to the UVs
            assert!((t.position.abs().max_element() - r.bounds.max.x).abs() < 1e-3);
            assert!(t.tangent.dot(t.normal).abs() < 1e-4 && t.bitangent.cross(t.normal).dot(t.tangent).abs() > 0.99);
            let tri = r.indices[t.tri as usize];
            let back = (0..3).map(|k| r.uvs[tri[k] as usize] * t.weights[k]).sum::<Vec2>() * 256.0;
            assert!(back.distance(vec2((i % 256) as f32 + 0.5, (i / 256) as f32 + 0.5)) < 1e-2);
        }
    }
    #[test]
    fn finds_the_side_it_looks_to() {
        // a thin shell: the outside must not read the inside
        let (outer, inner) = (ball(1.0), ball(0.9));
        let shell = crate::join::join(&[crate::join::Part { mesh: &outer, transform: Affine3A::IDENTITY, materials: None }, crate::join::Part { mesh: &crate::edit::flip(&inner, &(0..inner.face_count() as u32).collect::<Vec<_>>()), transform: Affine3A::IDENTITY, materials: None }]);
        let r = RenderMesh::from_mesh(&shell);
        let o = Origin::new(&r);
        for d in [Vec3::X, vec3(0.3, 0.5, 0.8), vec3(-0.7, 0.1, 0.4)] {
            let n = d.normalize();
            assert!(o.at(n * 0.93, n, 0.2).unwrap().position.length() > 0.94);
            assert!(o.at(n * 0.95, -n, 0.2).unwrap().position.length() < 0.92);
            assert!(o.openness(n * 1.0, n, 3.0, 32, &mut Rng::new(1)) > 0.99);
            assert!(o.openness(n * 0.88, -n, 3.0, 32, &mut Rng::new(1)) < 0.01);
        }
        assert!(o.at(Vec3::splat(5.0), Vec3::X, 0.1).is_none());
    }
    #[test]
    fn gaps_take_the_colours_beside_them() {
        let mut p = vec![Vec4::ZERO; 64 * 64];
        for y in 0..64 {
            for x in 0..20 {
                p[y * 64 + x] = vec4(1.0, 0.0, 0.0, 1.0);
                p[y * 64 + 63 - x] = vec4(0.0, 0.0, 1.0, 1.0);
            }
        }
        spread(&mut p, 64);
        assert!(p[30 * 64 + 22].x > 0.9 && p[30 * 64 + 41].z > 0.9 && p[30 * 64 + 22].w == 0.0);
        assert!(p.iter().all(|c| (c.x + c.z - 1.0).abs() < 1e-4));
    }
    #[test]
    fn an_island_keeps_its_colour_around_it() {
        // wherever its edge lies, the nearer half of the gap is its own
        for left in 17..25 {
            let mut p = vec![Vec4::ZERO; 64 * 64];
            for y in 0..64 {
                (0..left).for_each(|x| p[y * 64 + x] = vec4(1.0, 0.0, 0.0, 1.0));
                (left + 16..64).for_each(|x| p[y * 64 + x] = vec4(0.0, 0.0, 1.0, 1.0));
            }
            spread(&mut p, 64);
            for y in 0..64 {
                for x in left..left + 7 { assert!(p[y * 64 + x].x > 0.999, "{left}: {x} {y}") }
                for x in left + 9..left + 16 { assert!(p[y * 64 + x].z > 0.999, "{left}: {x} {y}") }
            }
        }
    }
}
