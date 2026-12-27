//! Shape keys and bones moving the vertices of a mesh.

use crate::rig::Rig;
use genga_core::*;
use rayon::prelude::*;
use std::sync::Arc;

/// Which vertices each shape key moves, and how far.
pub(crate) struct ShapeTable {
    keys: Vec<Moves>,
}
/// Runs of vertices that follow each other: (first vertex, where its moves start).
#[derive(Default)]
struct Moves {
    runs: Vec<(u32, u32)>,
    by: Vec<Vec3>,
}
impl Moves {
    fn between(basis: &[Vec3], key: &[Vec3]) -> Moves {
        let mut m = Moves::default();
        let mut end = usize::MAX; // of the last run
        for (i, d) in key.iter().zip(basis).map(|(k, b)| *k - *b).enumerate().filter(|(_, d)| *d != Vec3::ZERO && d.is_finite()) {
            // a short gap costs less than another run
            if end != usize::MAX && i - end < 4 {
                m.by.resize(m.by.len() + i - end, Vec3::ZERO);
            } else {
                m.runs.push((i as u32, m.by.len() as u32));
            }
            m.by.push(d);
            end = i + 1;
        }
        m
    }
    /// Add the moves times `v` to `part`, which starts at vertex `from`.
    fn add(&self, part: &mut [Vec3], from: usize, v: f32) {
        let first = self.runs.partition_point(|r| (r.0 as usize) <= from).saturating_sub(1);
        for (i, (start, at)) in self.runs.iter().enumerate().skip(first) {
            let start = *start as usize;
            if start >= from + part.len() {
                break;
            }
            let by = &self.by[*at as usize..self.runs.get(i + 1).map_or(self.by.len(), |r| r.1 as usize)];
            let (skip, to) = (from.saturating_sub(start).min(by.len()), start.saturating_sub(from));
            for (p, d) in part[to..].iter_mut().zip(&by[skip..]) {
                *p += *d * v;
            }
        }
    }
}
impl ShapeTable {
    pub fn new(m: &Mesh) -> ShapeTable {
        let Some(basis) = m.shape_keys.first().map(|b| &b.positions) else { return ShapeTable { keys: vec![] } };
        ShapeTable { keys: m.shape_keys.par_iter().map(|k| Moves::between(basis, &k.positions)).collect() }
    }
}

/// The mesh with shape keys mixed in: (key index, value) pairs.
pub(crate) fn apply_shapes(m: &Arc<Mesh>, t: &ShapeTable, values: &[(u32, f32)]) -> Arc<Mesh> {
    let on: Vec<(&Moves, f32)> = values.iter().filter_map(|(k, v)| Some((t.keys.get(*k as usize)?, *v))).filter(|(d, _)| !d.by.is_empty()).collect();
    if on.is_empty() {
        return m.clone();
    }
    let mut p = m.positions.to_vec();
    // small enough that a piece stays in the fast cache while all keys pass over it
    const CHUNK: usize = 2048;
    let work = |(c, part): (usize, &mut [Vec3])| on.iter().for_each(|(d, v)| d.add(part, c * CHUNK, *v));
    if on.iter().map(|d| d.0.by.len()).sum::<usize>() > 20_000 { p.par_chunks_mut(CHUNK).enumerate().for_each(work) } else { p.chunks_mut(CHUNK).enumerate().for_each(work) }
    let mut out = Mesh { positions: p.into(), primitive: None, ..(**m).clone() };
    if out.corner_normals.len() == out.corner_count() {
        out.corner_normals = follow(m, &out.positions).into();
    }
    Arc::new(out)
}

/// Custom normals after vertices moved: they keep their angle to the real surface.
fn follow(m: &Mesh, moved: &[Vec3]) -> Vec<Vec3> {
    let mut out = m.corner_normals.to_vec();
    let touched: Vec<bool> = moved.iter().zip(&m.positions).map(|(a, b)| a != b).collect();
    let mut sums = vec![(Vec3::ZERO, Vec3::ZERO); m.vert_count()];
    let mut faces = vec![];
    for f in 0..m.face_count() {
        let v = m.face_verts(f);
        if v.iter().any(|v| touched[*v as usize]) {
            faces.push(f);
            let normal = |p: &[Vec3]| (0..v.len()).map(|i| (p[v[i] as usize] - p[v[0] as usize]).cross(p[v[(i + 1) % v.len()] as usize] - p[v[0] as usize])).sum::<Vec3>();
            let (a, b) = (normal(&m.positions), normal(moved));
            for v in v {
                let s = &mut sums[*v as usize];
                *s = (s.0 + a, s.1 + b);
            }
        }
    }
    for f in faces {
        for c in m.face_range(f) {
            let (a, b) = sums[m.corner_verts[c] as usize];
            if let (Some(a), Some(b)) = (a.try_normalize(), b.try_normalize()) {
                out[c] = Quat::from_rotation_arc(a, b) * out[c];
            }
        }
    }
    out
}

/// Vertex weights sorted out for one mesh and one skeleton.
pub(crate) struct SkinTable {
    weights: Deform,
    groups: Vec<String>,
    rig: Arc<Rig>,
    start: Vec<u32>,
    /// (bone, weight); the weights of a vertex add up to 1
    items: Vec<(u32, f32)>,
}
impl SkinTable {
    pub fn get<'a>(m: &Mesh, rig: &Arc<Rig>, known: impl IntoIterator<Item = &'a Arc<SkinTable>>) -> Arc<SkinTable> {
        let fits = |t: &SkinTable| Arc::ptr_eq(&t.rig, rig) && t.weights.weights.ptr_eq(&m.deform.weights) && t.weights.offsets.ptr_eq(&m.deform.offsets) && t.groups == m.vertex_groups;
        if let Some(t) = known.into_iter().find(|t| fits(t)) {
            return t.clone();
        }
        // vertex groups and bones belong together by name
        let bone: Vec<Option<u32>> = m.vertex_groups.iter().map(|g| rig.armature.bones.get_full(g).filter(|(.., b)| b.use_deform).map(|(i, ..)| i as u32)).collect();
        let mut start = vec![0u32];
        let mut items: Vec<(u32, f32)> = Vec::with_capacity(m.deform.weights.len());
        for v in 0..m.vert_count() {
            let from = items.len();
            let row = if m.deform.offsets.len() == m.vert_count() + 1 { m.deform.of(v) } else { &[] };
            items.extend(row.iter().filter(|w| w.weight > 0.0).filter_map(|w| Some((bone.get(w.group as usize).copied().flatten()?, w.weight))));
            let sum: f32 = items[from..].iter().map(|i| i.1).sum();
            if sum > 1e-6 { items[from..].iter_mut().for_each(|i| i.1 /= sum) } else { items.truncate(from) }
            start.push(items.len() as u32);
        }
        Arc::new(SkinTable { weights: m.deform.clone(), groups: m.vertex_groups.clone(), rig: rig.clone(), start, items })
    }
}

/// Move a mesh with its skeleton. `to_armature`: mesh space -> armature space.
pub(crate) fn skin(m: &Arc<Mesh>, t: &SkinTable, pose: &[Affine3A], to_armature: &Affine3A, keep_volume: bool) -> Arc<Mesh> {
    if t.items.is_empty() || pose.len() != t.rig.bones.len() || t.start.len() != m.vert_count() + 1 {
        return m.clone();
    }
    let back = to_armature.inverse();
    if !back.is_finite() {
        return m.clone();
    }
    // bind space -> posed, seen from the mesh
    let bones: Vec<Affine3A> = pose.iter().zip(&t.rig.bones).map(|(p, b)| back * (*p * b.rest_inv) * *to_armature).collect();
    let row = |v: usize| &t.items[t.start[v] as usize..t.start[v + 1] as usize];
    let custom = m.corner_normals.len() == m.corner_count() && m.corner_count() > 0;
    let mix: Vec<Affine3A>;
    let positions: Vec<Vec3>;
    if keep_volume {
        let dual: Vec<Dual> = bones.iter().map(Dual::of).collect();
        mix = (0..m.vert_count()).into_par_iter().with_min_len(1024).map(|v| if row(v).is_empty() { Affine3A::IDENTITY } else { Dual::blend(&dual, row(v)) }).collect();
        positions = mix.par_iter().zip(m.positions.par_iter()).with_min_len(4096).map(|(a, p)| a.transform_point3(*p)).collect();
    } else {
        let blend = |v: usize| match row(v) {
            [] => Affine3A::IDENTITY,
            [(b, _)] => bones[*b as usize],
            r => r.iter().fold(Affine3A::ZERO, |s, (b, w)| {
                let b = &bones[*b as usize];
                Affine3A { matrix3: s.matrix3 + b.matrix3 * *w, translation: s.translation + b.translation * *w }
            }),
        };
        if custom {
            mix = (0..m.vert_count()).into_par_iter().with_min_len(1024).map(blend).collect();
            positions = mix.par_iter().zip(m.positions.par_iter()).with_min_len(4096).map(|(a, p)| a.transform_point3(*p)).collect();
        } else {
            mix = vec![];
            positions = (0..m.vert_count()).into_par_iter().with_min_len(1024).map(|v| blend(v).transform_point3(m.positions[v])).collect();
        }
    }
    let mut out = Mesh { positions: positions.into(), primitive: None, ..(**m).clone() };
    if custom {
        // normals turn with the inverse transpose; up to a factor that is the cofactor matrix
        let turn: Vec<Mat3A> = mix.par_iter().with_min_len(1024).map(|a| { let m = &a.matrix3; Mat3A::from_cols(m.y_axis.cross(m.z_axis), m.z_axis.cross(m.x_axis), m.x_axis.cross(m.y_axis)) }).collect();
        out.corner_normals = m.corner_normals.par_iter().zip(m.corner_verts.par_iter()).with_min_len(2048).map(|(n, v)| Vec3::from(turn[*v as usize] * Vec3A::from(*n)).normalize_or(*n)).collect::<Vec<_>>().into();
    }
    Arc::new(out)
}

/// A rigid motion as a dual quaternion, with what it does besides (scale) kept apart.
struct Dual {
    real: Quat,
    dual: Quat,
    scale: Mat3A,
}
impl Dual {
    fn of(m: &Affine3A) -> Dual {
        let r = crate::constraints::polar(m.matrix3);
        let q = Quat::from_mat3a(&r).normalize();
        let t = m.translation;
        Dual { real: q, dual: Quat::from_xyzw(t.x, t.y, t.z, 0.0) * q * 0.5, scale: r.transpose() * m.matrix3 }
    }
    fn blend(all: &[Dual], row: &[(u32, f32)]) -> Affine3A {
        let first = all[row[0].0 as usize].real;
        let zero = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
        let (mut real, mut dual, mut scale) = (zero, zero, Mat3A::ZERO);
        for (b, w) in row {
            let d = &all[*b as usize];
            let s = if d.real.dot(first) < 0.0 { -*w } else { *w };
            real = real + d.real * s;
            dual = dual + d.dual * s;
            scale += d.scale * *w;
        }
        let len = real.length();
        if len < 1e-6 {
            return Affine3A::IDENTITY;
        }
        let (real, dual) = (real * (1.0 / len), dual * (1.0 / len));
        let t = dual * real.conjugate() * 2.0;
        Affine3A { matrix3: Mat3A::from_quat(real) * scale, translation: Vec3A::new(t.x, t.y, t.z) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tube along Z with two bones, bent at the middle.
    fn tube() -> (Arc<Mesh>, Arc<Rig>) {
        let mut m = Primitive::Cylinder { vertices: 16, radius: 0.2, depth: 2.0, caps: false }.build();
        m.vertex_groups = vec!["Low".into(), "High".into(), "Nothing".into()];
        let rows: Vec<Vec<VertWeight>> = m.positions.iter().map(|p| if p.z > 0.0 { vec![VertWeight { group: 1, weight: 0.5 }, VertWeight { group: 2, weight: 9.0 }] } else { vec![VertWeight { group: 0, weight: 1.0 }] }).collect();
        m.deform = Deform::from_rows(&rows);
        let mut a = Armature::default();
        a.bones.insert("Low".into(), Bone { head: vec3(0.0, 0.0, -1.0), tail: Vec3::ZERO, ..Default::default() });
        a.bones.insert("High".into(), Bone { head: Vec3::ZERO, tail: vec3(0.0, 0.0, 1.0), parent: Some("Low".into()), ..Default::default() });
        (Arc::new(m), Arc::new(Rig::new("A", &Arc::new(a), &Object::default(), &[], &mut vec![])))
    }
    #[test]
    fn weights_are_normalised_and_foreign_groups_ignored() {
        let (m, rig) = tube();
        let t = SkinTable::get(&m, &rig, []);
        let mut pose: Vec<Affine3A> = rig.bones.iter().map(|b| b.rest).collect();
        assert!(skin(&m, &t, &pose, &Affine3A::IDENTITY, false).positions.iter().zip(&m.positions).all(|(a, b)| a.abs_diff_eq(*b, 1e-5)));
        pose[1] = Affine3A::from_rotation_x(-1.0) * pose[1];
        for keep in [false, true] {
            let s = skin(&m, &t, &pose, &Affine3A::IDENTITY, keep);
            for (a, b) in s.positions.iter().zip(&m.positions) {
                let want = if b.z > 0.0 { Quat::from_rotation_x(-1.0) * *b } else { *b };
                assert!(a.abs_diff_eq(want, 1e-5), "{a} {want}");
            }
        }
        // the mesh sits elsewhere: the result is the same shape in the world
        let place = Affine3A::from_scale_rotation_translation(vec3(2.0, 2.0, 2.0), Quat::from_rotation_z(0.5), vec3(0.3, 0.0, 0.1));
        let s = skin(&m, &t, &pose, &place, false);
        for (a, b) in s.positions.iter().zip(&m.positions).filter(|(_, b)| b.z > 0.0) {
            assert!(place.transform_point3(*a).abs_diff_eq(Quat::from_rotation_x(-1.0) * place.transform_point3(*b), 1e-4));
        }
    }
    #[test]
    fn volume_is_kept_when_twisting() {
        let (m, rig) = tube();
        let mut half = (*m).clone();
        half.deform = Deform::from_rows(&vec![vec![VertWeight { group: 0, weight: 0.5 }, VertWeight { group: 1, weight: 0.5 }]; m.vert_count()]);
        let half = Arc::new(half);
        let t = SkinTable::get(&half, &rig, []);
        let mut pose: Vec<Affine3A> = rig.bones.iter().map(|b| b.rest).collect();
        pose[1] = Affine3A::from_rotation_z(3.0) * pose[1];
        let radius = |keep| skin(&half, &t, &pose, &Affine3A::IDENTITY, keep).positions.iter().map(|p| p.truncate().length()).fold(f32::MAX, f32::min);
        assert!((radius(true) - 0.2).abs() < 1e-4);
        assert!(radius(false) < 0.05);
    }
    #[test]
    fn scattered_moves_land_where_they_belong() {
        let mut rng = Rng::new(1);
        for gap in [1, 3, 40] {
            let basis: Vec<Vec3> = (0..9000).map(|_| rng.unit_vec3()).collect();
            let key: Vec<Vec3> = basis.iter().map(|b| if rng.index(gap) == 0 { *b + rng.unit_vec3() } else { *b }).collect();
            let m = Moves::between(&basis, &key);
            let mut p = basis.clone();
            p.chunks_mut(700).enumerate().for_each(|(c, part)| m.add(part, c * 700, 1.0));
            assert!(p.iter().zip(&key).all(|(a, b)| a.abs_diff_eq(*b, 1e-6)), "{gap}");
        }
        assert!(Moves::between(&[Vec3::X; 5], &[Vec3::X; 5]).runs.is_empty());
    }
    #[test]
    fn shape_keys_add_up_and_custom_normals_follow() {
        let mut m = Primitive::Grid { x_subdivisions: 4, y_subdivisions: 4, size: 2.0 }.build();
        let tilt = |a: f32| m.positions.iter().map(|p| vec3(p.x, p.y, p.x * a)).collect::<Vec<_>>();
        m.shape_keys = vec![ShapeKey { name: "Basis".into(), positions: m.positions.clone() }, ShapeKey { name: "A".into(), positions: tilt(1.0).into() }, ShapeKey { name: "B".into(), positions: tilt(-0.5).into() }];
        m.corner_normals = vec![vec3(0.0, 0.6, 0.8); m.corner_count()].into();
        let m = Arc::new(m);
        let t = ShapeTable::new(&m);
        let s = apply_shapes(&m, &t, &[(1, 1.0), (2, 1.0), (9, 1.0)]);
        assert!(s.positions.iter().all(|p| (p.z - p.x * 0.5).abs() < 1e-6));
        let turn = Quat::from_rotation_arc(Vec3::Z, vec3(-0.5, 0.0, 1.0).normalize());
        assert!(s.corner_normals.iter().all(|n| n.abs_diff_eq(turn * vec3(0.0, 0.6, 0.8), 1e-4)));
        assert!(Arc::ptr_eq(&m, &apply_shapes(&m, &t, &[(0, 1.0)])));
    }
}
