//! Modifiers that only move vertices.

use crate::carry::{group_weights, vert_edges};
use crate::modifiers::ModifierContext;
use crate::{bvh::MeshBvh, curve::Path, texture};
use genga_core::*;
use rayon::prelude::*;
use std::sync::{Arc, Mutex};

const CHUNK: usize = 2048;

/// The mesh with new positions. Imported normals turn along with the surface.
pub(super) fn moved(m: &Mesh, positions: Vec<Vec3>) -> Mesh {
    let mut out = Mesh { primitive: None, ..m.clone() };
    if !m.corner_normals.is_empty() {
        out.corner_normals = turn_normals(m, &positions).into();
    }
    out.positions = positions.into();
    out
}
/// Rotate custom normals by how each vertex's surroundings rotated.
fn turn_normals(m: &Mesh, new: &[Vec3]) -> Vec<Vec3> {
    let after = Mesh { positions: new.to_vec().into(), ..m.clone() };
    let (n0, n1) = (m.vert_normals(), after.vert_normals());
    // any edge of the vertex gives the direction around the normal
    let mut other = vec![u32::MAX; m.vert_count()];
    for e in &m.edges {
        other[e[0] as usize] = e[1];
        other[e[1] as usize] = e[0];
    }
    let frame = |n: Vec3, d: Vec3| {
        let t = (d - n * d.dot(n)).try_normalize().unwrap_or_else(|| n.any_orthonormal_vector());
        Mat3::from_cols(t, n.cross(t), n)
    };
    let turn: Vec<Mat3> = (0..m.vert_count())
        .into_par_iter()
        .with_min_len(CHUNK)
        .map(|v| {
            let o = other[v] as usize;
            if o == u32::MAX as usize {
                return Mat3::IDENTITY;
            }
            frame(n1[v], new[o] - new[v]) * frame(n0[v], m.positions[o] - m.positions[v]).transpose()
        })
        .collect();
    m.corner_normals.par_iter().zip(&m.corner_verts[..]).with_min_len(CHUNK).map(|(n, v)| (turn[*v as usize] * *n).normalize_or(Vec3::Z)).collect()
}
fn map(m: &Mesh, f: impl Fn(usize, Vec3) -> Vec3 + Sync) -> Mesh {
    moved(m, m.positions.par_iter().enumerate().with_min_len(CHUNK).map(|(i, p)| { let q = f(i, *p); if q.is_finite() { q } else { *p } }).collect())
}
/// Like `map`, but only part of the way where a vertex group says so. A group that does not exist
/// is ignored.
fn map_weighted(m: &Mesh, group: &str, f: impl Fn(usize, Vec3) -> Vec3 + Sync) -> Mesh {
    match group_weights(m, group) {
        None => map(m, f),
        Some(w) => map(m, |i, p| if w[i] == 0.0 { p } else { p.lerp(f(i, p), w[i]) }),
    }
}

// ---------------------------------------------------------------- armature

pub(super) fn armature(m: &Mesh, object: &str, volume: bool, cx: &ModifierContext) -> Option<Mesh> {
    let skin = cx.scene.skin_matrices(object)?;
    if m.deform.is_empty() || m.deform.offsets.len() != m.vert_count() + 1 {
        return None;
    }
    let to_arm = cx.scene.matrix_world(object)?.inverse() * cx.matrix_world;
    let back = to_arm.inverse();
    // per vertex group: the bone's whole matrix in mesh space
    let bones: Vec<Option<Affine3A>> = m.vertex_groups.iter().map(|g| skin.get(g).map(|s| back * *s * to_arm).filter(|m| m.is_finite())).collect();
    if bones.iter().all(|b| b.is_none()) {
        return None;
    }
    let d = &m.deform;
    let has_normals = !m.corner_normals.is_empty();
    let (mut pos, mut turn) = (vec![Vec3::ZERO; m.vert_count()], vec![Mat3A::IDENTITY; if has_normals { m.vert_count() } else { 0 }]);
    let pass = |v: usize, blend: &dyn Fn(&[VertWeight], Vec3A) -> Option<(Vec3A, Mat3A)>| blend(d.of(v), m.positions[v].into());
    let run = |pos: &mut [Vec3], turn: &mut [Mat3A], blend: &(dyn Fn(&[VertWeight], Vec3A) -> Option<(Vec3A, Mat3A)> + Sync)| {
        if turn.is_empty() {
            pos.par_chunks_mut(CHUNK).enumerate().for_each(|(k, out)| {
                for (i, o) in out.iter_mut().enumerate() {
                    let v = k * CHUNK + i;
                    *o = pass(v, blend).map_or(m.positions[v], |r| r.0.into());
                }
            });
        } else {
            pos.par_chunks_mut(CHUNK).zip(turn.par_chunks_mut(CHUNK)).enumerate().for_each(|(k, (out, t))| {
                for (i, o) in out.iter_mut().enumerate() {
                    let v = k * CHUNK + i;
                    let r = pass(v, blend);
                    *o = r.map_or(m.positions[v], |r| r.0.into());
                    t[i] = r.map_or(Mat3A::IDENTITY, |r| r.1);
                }
            });
        }
    };
    if volume {
        let dq: Vec<Option<Dual>> = bones.iter().map(|b| b.map(|b| Dual::new(&b))).collect();
        run(&mut pos, &mut turn, &|w, p| Dual::blend(w, &dq).map(|(s, r, t)| { let m = Mat3A::from_quat(r) * s; (m * p + t, m) }));
    } else {
        let one = |w: &[VertWeight], p: Vec3A| {
            let mut a = [Vec3A::ZERO; 4];
            let mut sum = 0.0;
            for x in w {
                if let Some(b) = &bones[x.group as usize] {
                    a[0] += b.matrix3.x_axis * x.weight;
                    a[1] += b.matrix3.y_axis * x.weight;
                    a[2] += b.matrix3.z_axis * x.weight;
                    a[3] += b.translation * x.weight;
                    sum += x.weight;
                }
            }
            if sum <= 1e-4 {
                return None;
            }
            let k = 1.0 / sum;
            let m3 = Mat3A::from_cols(a[0] * k, a[1] * k, a[2] * k);
            Some((m3 * p + a[3] * k, m3))
        };
        run(&mut pos, &mut turn, &one);
    }
    let mut out = Mesh { primitive: None, positions: pos.into(), ..m.clone() };
    if has_normals {
        let n: Vec<Vec3> = m
            .corner_normals
            .par_iter()
            .zip(&m.corner_verts[..])
            .with_min_len(CHUNK)
            .map(|(n, v)| {
                // cofactor matrix: right for normals under any scale
                let t = &turn[*v as usize];
                let n = Vec3A::from(*n);
                Vec3::from(t.y_axis.cross(t.z_axis) * n.x + t.z_axis.cross(t.x_axis) * n.y + t.x_axis.cross(t.y_axis) * n.z).normalize_or(Vec3::Z)
            })
            .collect();
        out.corner_normals = n.into();
    }
    Some(out)
}

/// A bone as stretch, then rotation, then translation, the last two as a dual quaternion.
#[derive(Clone, Copy)]
struct Dual {
    stretch: Mat3A,
    real: Quat,
    dual: Quat,
}
impl Dual {
    fn new(m: &Affine3A) -> Dual {
        // polar decomposition by averaging with the inverse transpose
        let mut r = m.matrix3;
        if r.determinant() < 0.0 {
            r = Mat3A::from_cols(-r.x_axis, -r.y_axis, -r.z_axis);
        }
        for _ in 0..12 {
            let next = (r + r.inverse().transpose()) * 0.5;
            if !next.is_finite() {
                r = Mat3A::IDENTITY;
                break;
            }
            r = next;
        }
        let real = Quat::from_mat3a(&r).normalize();
        let t = m.translation;
        Dual { stretch: Mat3A::from_quat(real).transpose() * m.matrix3, real, dual: Quat::from_xyzw(t.x, t.y, t.z, 0.0) * real * 0.5 }
    }
    fn blend(w: &[VertWeight], bones: &[Option<Dual>]) -> Option<(Mat3A, Quat, Vec3A)> {
        let mut pivot: Option<Quat> = None;
        let (mut s, mut a, mut b, mut sum) = (Mat3A::ZERO, Quat::from_xyzw(0.0, 0.0, 0.0, 0.0), Quat::from_xyzw(0.0, 0.0, 0.0, 0.0), 0.0);
        for x in w {
            if let Some(d) = &bones[x.group as usize] {
                let k = if pivot.get_or_insert(d.real).dot(d.real) < 0.0 { -x.weight } else { x.weight };
                a = a + d.real * k;
                b = b + d.dual * k;
                s += d.stretch * x.weight;
                sum += x.weight;
            }
        }
        let len = a.length();
        if sum <= 1e-4 || len < 1e-6 {
            return None;
        }
        let (r, d) = (a * (1.0 / len), b * (1.0 / len));
        let t = d * r.conjugate() * 2.0;
        Some((s * (1.0 / sum), r, vec3(t.x, t.y, t.z).into()))
    }
}

// ---------------------------------------------------------------- displace, bend, smooth, cast, wave

pub(super) fn displace(m: &Mesh, strength: f32, mid: f32, direction: DisplaceDirection, tex: &Texture, group: &str, cx: &ModifierContext) -> Mesh {
    let image = if tex.kind == TextureKind::Image { tex.image.as_deref().and_then(|n| cx.scene.image(n)).and_then(|i| texture::pixels(&i)) } else { None };
    if tex.kind == TextureKind::Image && image.is_none() {
        return m.clone();
    }
    // images follow the UV map; without one they are laid over -1..1 of the XY plane
    let uv: Option<Vec<Vec2>> = image.as_ref().and_then(|_| m.uv_maps.get(m.active_uv)).filter(|u| u.data.len() == m.corner_count() && !u.data.is_empty()).map(|u| {
        let mut out = vec![Vec2::ZERO; m.vert_count()];
        for (c, v) in m.corner_verts.iter().enumerate().rev() {
            out[*v as usize] = u.data[c];
        }
        out
    });
    let normals = if direction == DisplaceDirection::Normal { m.vert_normals() } else { vec![] };
    map_weighted(m, group, |i, p| {
        let color = match &image {
            Some(img) => {
                let q = uv.as_ref().map_or(vec2(p.x, p.y) * 0.5 + 0.5, |u| u[i]);
                img.sample(q + vec2(tex.offset.x, tex.offset.y))
            }
            None if direction == DisplaceDirection::Rgb => texture::color(tex, p),
            None => Vec3::splat(texture::value(tex, p)),
        };
        let v = (color.x + color.y + color.z) / 3.0 - mid;
        let dir = match direction {
            DisplaceDirection::Normal => normals[i] * v,
            DisplaceDirection::X => Vec3::X * v,
            DisplaceDirection::Y => Vec3::Y * v,
            DisplaceDirection::Z => Vec3::Z * v,
            DisplaceDirection::Rgb => color - mid,
        };
        p + dir * strength
    })
}

pub(super) struct SimpleDeform {
    pub method: DeformMethod,
    pub axis: Axis,
    pub angle: f32,
    pub factor: f32,
    pub limits: [f32; 2],
}
impl SimpleDeform {
    /// `space`: from the mesh to the space the deformation happens in.
    pub fn run(&self, m: &Mesh, space: Affine3A) -> Mesh {
        let back = space.inverse();
        if !back.is_finite() {
            return m.clone();
        }
        // (coordinate that drives it, the two that react)
        let bend = self.method == DeformMethod::Bend;
        let along = match (bend, self.axis) {
            (true, Axis::Z) => 0,
            (true, _) => 2,
            (false, a) => a.index(),
        };
        let (lo, hi) = m.positions.iter().map(|p| space.transform_point3(*p)[along]).fold((f32::INFINITY, f32::NEG_INFINITY), |a, x| (a.0.min(x), a.1.max(x)));
        let size = hi - lo;
        let (l0, l1) = (self.limits[0].clamp(0.0, 1.0), self.limits[1].clamp(0.0, 1.0));
        let (a, b) = (lo + size * l0.min(l1), lo + size * l1);
        let amount = if matches!(self.method, DeformMethod::Twist | DeformMethod::Bend) { self.angle } else { self.factor };
        let f = amount / (b - a);
        if !f.is_finite() || f.abs() < 1e-7 {
            return m.clone();
        }
        let (u, w) = ((along + 1) % 3, (along + 2) % 3);
        map(m, |_, p| {
            let mut q = space.transform_point3(p);
            let t = q[along].clamp(a, b);
            match self.method {
                DeformMethod::Twist => {
                    let (s, c) = (t * f).sin_cos();
                    (q[u], q[w]) = (q[u] * c - q[w] * s, q[u] * s + q[w] * c);
                }
                DeformMethod::Taper => {
                    q[u] *= 1.0 + t * f;
                    q[w] *= 1.0 + t * f;
                }
                DeformMethod::Stretch => {
                    let k = t * t * f + 1.0 - f;
                    q[u] *= k;
                    q[w] *= k;
                    q[along] += t * f;
                }
                DeformMethod::Bend => {
                    let to = if self.axis == Axis::Y { 0 } else { 1 };
                    let ((s, c), over, r) = ((t * f).sin_cos(), q[along] - t, 1.0 / f);
                    let y = q[to] - r;
                    q[to] = y * c + r + s * over;
                    q[along] = -y * s + c * over;
                }
            }
            back.transform_point3(q)
        })
    }
}

pub(super) fn smooth(m: &Mesh, factor: f32, iterations: u32, axes: [bool; 3], group: &str) -> Mesh {
    let ve = vert_edges(m);
    let weight = group_weights(m, group);
    let mask = Vec3::from_array(axes.map(|a| a as u32 as f32));
    let mut p = m.positions.to_vec();
    for _ in 0..iterations.min(10_000) {
        p = (0..p.len())
            .into_par_iter()
            .with_min_len(CHUNK)
            .map(|v| {
                let e = ve.of(v);
                let k = factor * weight.as_ref().map_or(1.0, |w| w[v]);
                if e.is_empty() || k == 0.0 {
                    return p[v];
                }
                let mid = e.iter().map(|e| { let e = m.edges[*e as usize]; p[(e[0] ^ e[1] ^ v as u32) as usize] }).sum::<Vec3>() / e.len() as f32;
                p[v] + (mid - p[v]) * 0.5 * k * mask
            })
            .collect();
    }
    if p.iter().any(|p| !p.is_finite()) { m.clone() } else { moved(m, p) }
}

pub(super) fn cast(m: &Mesh, kind: CastType, factor: f32, radius: f32, size: f32) -> Mesh {
    if m.positions.is_empty() {
        return m.clone();
    }
    let mean = m.positions.iter().map(|p| p.length()).sum::<f32>() / m.vert_count() as f32;
    let len = if size > 0.0 { size } else if radius > 0.0 { radius } else { mean };
    let half = if size > 0.0 || radius > 0.0 { Vec3::splat(len) } else { m.positions.iter().fold(Vec3::ZERO, |a, p| a.max(p.abs())) };
    map(m, |_, p| {
        // with an own size, the radius limits the reach
        if size > 0.0 && radius > 0.0 && p.length() > radius {
            return p;
        }
        let to = match kind {
            CastType::Sphere => p.normalize_or_zero() * len,
            CastType::Cylinder => (vec2(p.x, p.y).normalize_or_zero() * len).extend(p.z),
            CastType::Cuboid => {
                // a flat mesh stays flat
                let k = (0..3).filter(|a| half[*a] > 0.0 && p[*a] != 0.0).map(|a| half[a] / p[a].abs()).fold(f32::INFINITY, f32::min);
                if k > 1e12 { p } else { p * k }
            }
        };
        if to == Vec3::ZERO || (kind == CastType::Cylinder && p.x == 0.0 && p.y == 0.0) { p } else { p.lerp(to, factor) }
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn wave(m: &Mesh, use_x: bool, use_y: bool, cyclic: bool, height: f32, width: f32, narrow: f32, speed: f32, time: f32, group: &str) -> Mesh {
    if width <= 0.0 || height == 0.0 || !(use_x || use_y) {
        return m.clone();
    }
    let floor = (-(width * narrow).powi(2)).exp();
    let front = time * speed;
    map_weighted(m, group, |_, p| {
        let d = match (use_x, use_y) {
            (true, true) => vec2(p.x, p.y).length(),
            (true, false) => p.x,
            _ => p.y,
        };
        let mut a = d - front;
        if cyclic {
            a = (a - width) % (2.0 * width) + width;
        }
        if a.abs() >= width { p } else { p + Vec3::Z * height * ((-(a * narrow).powi(2)).exp() - floor) }
    })
}

// ---------------------------------------------------------------- shrinkwrap, curve

/// Search trees of target meshes, kept while the mesh is alive and recently used.
pub(crate) fn bvh_of(m: &Arc<Mesh>) -> Arc<MeshBvh> {
    static CACHE: Mutex<Vec<(Arc<Mesh>, Arc<MeshBvh>)>> = Mutex::new(vec![]);
    let same = |a: &Arc<Mesh>| Arc::ptr_eq(a, m) || (a.positions.ptr_eq(&m.positions) && a.corner_verts.ptr_eq(&m.corner_verts) && a.face_offsets.ptr_eq(&m.face_offsets));
    if let Some(b) = CACHE.lock().unwrap().iter().find(|(a, _)| same(a)).map(|x| x.1.clone()) {
        return b;
    }
    let b = Arc::new(MeshBvh::new(m));
    let mut c = CACHE.lock().unwrap();
    if c.len() >= 8 {
        c.remove(0);
    }
    c.push((m.clone(), b.clone()));
    b
}

pub(super) fn shrinkwrap(m: &Mesh, target: &str, method: WrapMethod, offset: f32, group: &str, cx: &ModifierContext) -> Option<Mesh> {
    let mesh = cx.scene.mesh(target)?;
    let to = cx.scene.matrix_world(target)?.inverse() * cx.matrix_world;
    let back = to.inverse();
    if !to.is_finite() || !back.is_finite() || mesh.vert_count() == 0 {
        return None;
    }
    // work in the target's space, but measure in ours
    let place = |p: Vec3, hit: Vec3| {
        let hit = back.transform_point3(hit);
        hit + (p - hit).normalize_or_zero() * offset
    };
    if method == WrapMethod::NearestVertex {
        let tree = PointGrid::new(&mesh.positions);
        return Some(map_weighted(m, group, |_, p| place(p, mesh.positions[tree.nearest(to.transform_point3(p)) as usize])));
    }
    let tree = bvh_of(&mesh);
    if tree.is_empty() {
        return None;
    }
    let normals = if method == WrapMethod::Project { m.vert_normals() } else { vec![] };
    Some(map_weighted(m, group, |i, p| {
        let q = to.transform_point3(p);
        if method == WrapMethod::NearestSurfacepoint {
            return tree.nearest(q, f32::INFINITY).map_or(p, |h| place(p, h.position));
        }
        let d = to.transform_vector3(normals[i]);
        let (a, b) = (tree.ray(q, d, f32::INFINITY), tree.ray(q, -d, f32::INFINITY));
        match (a, b) {
            (Some(a), Some(b)) => place(p, if b.distance < a.distance { b.position } else { a.position }),
            (Some(h), None) | (None, Some(h)) => place(p, h.position),
            _ => p,
        }
    }))
}

/// Nearest-point lookup in a set of points.
pub(crate) struct PointGrid<'a> {
    points: &'a [Vec3],
    order: Vec<u32>,
    nodes: Vec<(usize, f32)>,
}
impl<'a> PointGrid<'a> {
    /// A balanced k-d tree stored in place: the median of every range splits it.
    pub fn new(points: &'a [Vec3]) -> Self {
        let mut order: Vec<u32> = (0..points.len() as u32).filter(|i| points[*i as usize].is_finite()).collect();
        let mut nodes = vec![(0, 0.0); order.len()];
        fn build(p: &[Vec3], order: &mut [u32], nodes: &mut [(usize, f32)]) {
            if order.len() <= 1 {
                return;
            }
            let b = order.iter().fold(Aabb::EMPTY, |mut b, i| { b.add(p[*i as usize]); b });
            let s = b.size();
            let axis = if s.x >= s.y && s.x >= s.z { 0 } else if s.y >= s.z { 1 } else { 2 };
            let mid = order.len() / 2;
            order.select_nth_unstable_by(mid, |a, b| p[*a as usize][axis].total_cmp(&p[*b as usize][axis]).then(a.cmp(b)));
            nodes[mid] = (axis, p[order[mid] as usize][axis]);
            let ((ol, or), (nl, nr)) = (order.split_at_mut(mid), nodes.split_at_mut(mid));
            rayon::join(|| build(p, ol, nl), || build(p, &mut or[1..], &mut nr[1..]));
        }
        build(points, &mut order, &mut nodes);
        PointGrid { points, order, nodes }
    }
    pub fn nearest(&self, q: Vec3) -> u32 {
        self.nearest_within(q, f32::INFINITY).unwrap_or(0)
    }
    pub fn nearest_within(&self, q: Vec3, r: f32) -> Option<u32> {
        let mut best = ((r * r).next_up(), u32::MAX);
        self.search(0, self.order.len(), q, &mut best);
        (best.1 != u32::MAX).then_some(best.1)
    }
    fn search(&self, a: usize, b: usize, q: Vec3, best: &mut (f32, u32)) {
        if a >= b {
            return;
        }
        let mid = a + (b - a) / 2;
        let i = self.order[mid];
        let d = self.points[i as usize].distance_squared(q);
        if d < best.0 {
            *best = (d, i);
        }
        let (axis, at) = self.nodes[mid];
        let side = q[axis] - at;
        let (near, far) = if side < 0.0 { ((a, mid), (mid + 1, b)) } else { ((mid + 1, b), (a, mid)) };
        self.search(near.0, near.1, q, best);
        if side * side < best.0 {
            self.search(far.0, far.1, q, best);
        }
    }
    /// Call `f` for every point within `r`.
    pub fn within(&self, q: Vec3, r: f32, f: &mut impl FnMut(u32)) {
        self.collect(0, self.order.len(), q, r, f);
    }
    fn collect(&self, a: usize, b: usize, q: Vec3, r: f32, f: &mut impl FnMut(u32)) {
        if a >= b {
            return;
        }
        let mid = a + (b - a) / 2;
        let i = self.order[mid];
        if self.points[i as usize].distance_squared(q) <= r * r {
            f(i);
        }
        let (axis, at) = self.nodes[mid];
        let side = q[axis] - at;
        if side <= r {
            self.collect(a, mid, q, r, f);
        }
        if side >= -r {
            self.collect(mid + 1, b, q, r, f);
        }
    }
}

pub(super) fn along_curve(m: &Mesh, object: &str, axis: Axis, group: &str, cx: &ModifierContext) -> Option<Mesh> {
    let curve = cx.scene.curve(object)?;
    let path = Path::of(&curve, 0);
    let total = path.length();
    if total <= 0.0 {
        return None;
    }
    let to = cx.scene.matrix_world(object)?.inverse() * cx.matrix_world;
    let back = to.inverse();
    if !to.is_finite() || !back.is_finite() {
        return None;
    }
    let a = axis.index();
    let (u, v) = ((a + 1) % 3, (a + 2) % 3);
    Some(map_weighted(m, group, |_, p| {
        let q = to.transform_point3(p);
        let s = q[a];
        let t = if path.cyclic { (s / total).rem_euclid(1.0) } else { s / total };
        let (mut c, d, up, r) = path.at(t);
        if !path.cyclic {
            // straight on beyond the ends
            c += d * (s - s.clamp(0.0, total));
        }
        back.transform_point3(c + (up.cross(d) * q[u] + up * q[v]) * r)
    }))
}
