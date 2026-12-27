//! Constraints: things that change a finished transform. The formulas were worked out by comparing
//! numbers with Blender, see `tests/blender`.

use genga_core::*;
use genga_geo::curve::Path;
use std::sync::Arc;

/// Where an object or bone sits, enough to express its transform in every [`Space`].
#[derive(Clone, Copy)]
pub(crate) enum Frame {
    /// what its parent (with the inverse matrix) does; without a parent, its own rotation
    Object { parent: Affine3A, own_rotation: Quat },
    Bone { armature: Affine3A, rest: Affine3A, fk: Fk },
}
impl Frame {
    pub fn to(&self, space: Space, world: Affine3A) -> Affine3A {
        match (*self, space) {
            (_, Space::World) => world,
            (Frame::Object { parent, own_rotation }, _) => Affine3A::from_quat(own_rotation.inverse()) * parent.inverse() * world,
            (Frame::Bone { armature, rest, fk }, s) => {
                let pose = armature.inverse() * world;
                match s {
                    Space::Pose => pose,
                    Space::LocalWithParent => rest.inverse() * pose,
                    _ => fk.basis_of(&pose),
                }
            }
        }
    }
    pub fn from(&self, space: Space, m: Affine3A) -> Affine3A {
        match (*self, space) {
            (_, Space::World) => m,
            (Frame::Object { parent, own_rotation }, _) => parent * Affine3A::from_quat(own_rotation) * m,
            (Frame::Bone { armature, rest, fk }, s) => {
                armature
                    * match s {
                        Space::Pose => m,
                        Space::LocalWithParent => rest * m,
                        _ => fk.pose_of(&m),
                    }
            }
        }
    }
    /// Rest axes in the armature's (for an object: the world's) space.
    fn rest_axes(&self) -> Mat3A {
        match self {
            Frame::Object { .. } => Mat3A::IDENTITY,
            Frame::Bone { rest, .. } => rest.matrix3,
        }
    }
}

/// How a bone follows its parent.
#[derive(Clone, Copy)]
pub(crate) struct Fk {
    /// what the parent does to a place given in this bone's rest space
    pub place: Affine3A,
    /// what it does to the bone's axes
    pub axes: Mat3A,
    /// ALIGNED: the parent's scale, applied along the child's own axes
    pub aligned: Option<Vec3>,
    /// location is ignored
    pub connected: bool,
}
impl Fk {
    pub fn new(b: &crate::rig::RigBone, parent: Option<&Affine3A>) -> Fk {
        let Some(p) = parent else { return Fk { place: b.rest, axes: b.rest.matrix3, aligned: None, connected: b.connected } };
        let place = *p * b.local;
        let (mut axes, mut aligned) = (place.matrix3, None);
        if !b.inherit_rotation || b.inherit_scale != InheritScale::Full {
            let square = unshear(p.matrix3);
            let long = column_lengths(&p.matrix3);
            let local = b.local.matrix3;
            // the child's axes, turned by the parent or not, before any scale
            let keep = if b.inherit_rotation { scale_columns(&square, Vec3::ONE) * local } else { b.rest.matrix3 };
            if !b.inherit_rotation {
                axes = b.rest.matrix3 * local.transpose() * Mat3A::from_diagonal(long) * local;
            }
            let volume = p.matrix3.determinant().abs();
            // shear takes volume away; lengths alone would give it back
            let even = (volume / long.element_product().max(1e-20)).cbrt();
            axes = match b.inherit_scale {
                InheritScale::Full => axes,
                InheritScale::FixShear => unshear(if b.inherit_rotation { axes } else { axes * even }),
                InheritScale::Aligned => {
                    aligned = Some(if b.inherit_rotation { column_lengths(&square) } else { long * even });
                    keep
                }
                InheritScale::Average => keep * volume.cbrt(),
                InheritScale::None => keep,
            };
        }
        Fk { place, axes, aligned, connected: b.connected }
    }
    pub fn pose_of(&self, basis: &Affine3A) -> Affine3A {
        let loc = if self.connected { Vec3A::ZERO } else { basis.translation };
        let mut m = self.axes * basis.matrix3;
        if let Some(s) = self.aligned {
            m = Mat3A::from_cols(m.x_axis * s.x, m.y_axis * s.y, m.z_axis * s.z);
        }
        Affine3A { matrix3: m, translation: self.place.transform_point3a(loc) }
    }
    /// Move and enlarge a posed bone, by [`crate::rig::RigBone::cheat`].
    pub fn cheated(&self, mut m: Affine3A, (at, scale): (Vec3A, f32)) -> Affine3A {
        m.translation += self.place.matrix3 * at;
        m.matrix3 *= scale;
        m
    }
    pub fn uncheated(&self, mut m: Affine3A, (at, scale): (Vec3A, f32)) -> Affine3A {
        m.translation -= self.place.matrix3 * at;
        m.matrix3 *= 1.0 / scale;
        m
    }
    pub fn basis_of(&self, pose: &Affine3A) -> Affine3A {
        let mut m = invert(self.axes) * pose.matrix3;
        if let Some(s) = self.aligned {
            let d = |x: f32| if x.abs() > 1e-9 { 1.0 / x } else { 0.0 };
            m = Mat3A::from_cols(m.x_axis * d(s.x), m.y_axis * d(s.y), m.z_axis * d(s.z));
        }
        Affine3A { matrix3: m, translation: self.place.inverse().transform_point3a(pose.translation) }
    }
}

/// What constraints need to know about the rest of the scene. `None` = the target does not exist.
pub(crate) trait Targets {
    /// world matrix of an object or bone (`head_tail`: how far along the bone)
    fn target(&self, object: &str, bone: &str, head_tail: f32) -> Option<(Affine3A, Frame)>;
    fn path(&self, object: &str) -> Option<Arc<Path>>;
    /// nearest point on an object's surface, in its object space, and the normal there
    fn nearest(&self, object: &str, local: Vec3) -> Option<(Vec3, Vec3)>;
}

/// Run a stack of constraints on `world`. IK is not handled here: it moves several bones.
/// `order` is the Euler order of the owner.
pub(crate) fn run(stack: &[Constraint], mut world: Affine3A, own: &Frame, order: RotationMode, length: f32, cx: &dyn Targets) -> Affine3A {
    for c in stack {
        if c.mute || c.influence <= 0.0 || matches!(c.kind, ConstraintKind::Ik { .. }) {
            continue;
        }
        if let Some(m) = one(c, world, own, order, length, cx) {
            if m.is_finite() {
                world = blend(&world, &m, c.influence);
            }
        }
    }
    world
}

fn one(c: &Constraint, world: Affine3A, own: &Frame, order: RotationMode, length: f32, cx: &dyn Targets) -> Option<Affine3A> {
    use ConstraintKind::*;
    let mut m = own.to(c.owner_space, world);
    let target = |t: &Option<String>, bone: &str| {
        let (w, f) = cx.target(t.as_deref()?, bone, c.head_tail)?;
        Some(match (c.target_space, &f) {
            (Space::LocalOwnerOrient, Frame::Bone { .. }) => {
                let l = f.to(Space::Local, w);
                let turn = linear(own.rest_axes().transpose() * f.rest_axes());
                turn * l * turn.inverse()
            }
            (s, _) => f.to(s, w),
        })
    };
    let place = |m: &Affine3A| Vec3::from(m.translation);
    let order = if matches!(order, RotationMode::Quaternion | RotationMode::AxisAngle) { RotationMode::Xyz } else { order };
    match &c.kind {
        CopyLocation { target: t, subtarget, use_x, use_y, use_z, use_offset, invert_x, invert_y, invert_z } => {
            let to = place(&target(t, subtarget)?);
            let at = place(&m);
            for (i, (on, back)) in [(*use_x, *invert_x), (*use_y, *invert_y), (*use_z, *invert_z)].into_iter().enumerate() {
                if on {
                    m.translation[i] = if back { -to[i] } else { to[i] } + if *use_offset { at[i] } else { 0.0 };
                }
            }
        }
        CopyRotation { target: t, subtarget, use_x, use_y, use_z, invert_x, invert_y, invert_z, mix_mode } => {
            let t = target(t, subtarget)?;
            let (loc, rot, scale) = square(&m);
            let q = square(&t).1;
            let (on, back) = ([*use_x, *use_y, *use_z], [*invert_x, *invert_y, *invert_z]);
            let (replace, add) = (*mix_mode == MixMode::Replace, *mix_mode == MixMode::Add);
            let q = if on == [true; 3] && back == [false; 3] && !add {
                q
            } else {
                let mine = small_euler(rot, order);
                let mut e = quat_to_euler_near(q, order, if replace { mine } else { Vec3::ZERO });
                for i in 0..3 {
                    e[i] = match (on[i], replace) {
                        (false, true) => mine[i],
                        (false, false) => 0.0,
                        (true, _) => if back[i] { -e[i] } else { e[i] },
                    } + if add { mine[i] } else { 0.0 };
                }
                euler_to_quat(e, order)
            };
            let q = match mix_mode {
                MixMode::Replace | MixMode::Add => q,
                MixMode::Before | MixMode::BeforeFull | MixMode::BeforeSplit => q * rot,
                MixMode::After | MixMode::AfterFull | MixMode::AfterSplit => rot * q,
            };
            m = Affine3A::from_scale_rotation_translation(scale, q, loc);
        }
        CopyScale { target: t, subtarget, use_x, use_y, use_z, use_offset, power } => {
            let to = column_lengths(&target(t, subtarget)?.matrix3);
            let mut s = column_lengths(&m.matrix3);
            for (i, on) in [*use_x, *use_y, *use_z].into_iter().enumerate() {
                if on {
                    s[i] = if *power == 1.0 { to[i] } else { to[i].powf(*power) } * if *use_offset { s[i] } else { 1.0 };
                }
            }
            m.matrix3 = scale_columns(&m.matrix3, s);
        }
        CopyTransforms { target: t, subtarget, mix_mode } => m = mix(*mix_mode, &target(t, subtarget)?, &m),
        Armature { targets } => {
            let mut sum = Mat4::ZERO;
            let mut all = 0.0;
            for t in targets.iter().filter(|t| t.weight > 0.0) {
                // bones that are gone do not count
                let Some((w, _)) = t.target.as_deref().and_then(|o| cx.target(o, &t.subtarget, 0.0)) else { continue };
                sum += Mat4::from(w) * t.inverse_matrix * t.weight;
                all += t.weight;
            }
            if all <= 0.0 {
                return None;
            }
            return Some(Affine3A::from_mat4(sum * (1.0 / all)) * m);
        }
        LimitLocation { min, max } => {
            for i in 0..3 {
                m.translation[i] = limit(m.translation[i], min[i], max[i]);
            }
        }
        LimitRotation { min, max } => {
            let (loc, rot, scale) = square(&m);
            let mut e = small_euler(rot, order);
            for i in 0..3 {
                e[i] = limit_angle(e[i], min[i], max[i]);
            }
            m = Affine3A::from_scale_rotation_translation(scale, euler_to_quat(e, order), loc);
        }
        LimitScale { min, max } => {
            let s = column_lengths(&m.matrix3);
            m.matrix3 = scale_columns(&m.matrix3, Vec3::from_array(std::array::from_fn(|i| limit(s[i], min[i], max[i]))));
        }
        LimitDistance { target: t, subtarget, distance, limit_mode } => {
            let to = place(&target(t, subtarget)?);
            let d = place(&m) - to;
            let len = d.length();
            let wrong = match limit_mode {
                LimitMode::Inside => len > *distance,
                LimitMode::Outside => len < *distance,
                LimitMode::OnSurface => true,
            };
            if *distance <= 0.0 || !wrong {
                return None;
            }
            // exactly on the target there is no direction to push it out
            m.translation = (to + d.try_normalize()? * *distance).into();
        }
        TrackTo { target: t, subtarget, track_axis, up_axis } => {
            let dir = place(&target(t, subtarget)?) - place(&m);
            let up = if up_axis.vec().dot(track_axis.vec()).abs() > 0.5 { side_axis(track_axis.vec()) } else { up_axis.vec().abs() };
            let q = track_rotation(dir.try_normalize()?, track_axis.vec(), up);
            let s = column_lengths(&m.matrix3);
            m.matrix3 = scale_columns(&Mat3A::from_quat(q), s);
        }
        DampedTrack { target: t, subtarget, track_axis } => {
            let dir = place(&target(t, subtarget)?) - place(&m);
            m.matrix3 = swing(m.matrix3 * Vec3A::from(track_axis.vec()), dir)? * m.matrix3;
        }
        LockedTrack { target: t, subtarget, track_axis, lock_axis } => {
            let dir = place(&target(t, subtarget)?) - place(&m);
            let lock = Vec3::from(m.matrix3 * Vec3A::from(lock_axis.vec())).try_normalize()?;
            let across = (dir - lock * dir.dot(lock)).try_normalize()?;
            let (l, t) = (lock_axis.vec(), track_axis.vec());
            if l.dot(t).abs() > 0.5 {
                return None;
            }
            let turn = Mat3::from_cols(across, lock, across.cross(lock)) * Mat3::from_cols(t, l, t.cross(l)).transpose();
            let s = column_lengths(&m.matrix3) * m.matrix3.determinant().signum();
            m.matrix3 = scale_columns(&turn.into(), s);
        }
        StretchTo { target: t, subtarget, rest_length, bulge, keep_axis } => {
            let dir = place(&target(t, subtarget)?) - place(&m);
            let dist = dir.length();
            m.matrix3 = unshear(m.matrix3);
            let s = column_lengths(&m.matrix3);
            let rest = if *rest_length > 0.0 { *rest_length } else if length > 0.0 { length } else { dist };
            if dist < 1e-9 || rest < 1e-9 {
                return None;
            }
            // the length it has now counts as rest length times its own scale
            let stretch = dist / (rest * s.y);
            let thin = (1.0 / stretch).max(0.0).powf(*bulge).sqrt();
            let y = Vec3A::from(dir) / dist;
            let turned = match keep_axis {
                KeepAxis::SwingY => swing(m.matrix3.y_axis, dir)? * m.matrix3,
                KeepAxis::PlaneX => {
                    let z = m.matrix3.x_axis.cross(y).try_normalize()?;
                    Mat3A::from_cols(y.cross(z) * s.x, y * s.y, z * s.z)
                }
                KeepAxis::PlaneZ => {
                    let x = y.cross(m.matrix3.z_axis).try_normalize()?;
                    Mat3A::from_cols(x * s.x, y * s.y, x.cross(y) * s.z)
                }
            };
            m.matrix3 = Mat3A::from_cols(turned.x_axis * thin, turned.y_axis * stretch, turned.z_axis * thin);
        }
        FollowPath { target: t, offset_factor, use_curve_follow, forward_axis, up_axis } => {
            let name = t.as_deref()?;
            let (curve, _) = cx.target(name, "", 0.0)?;
            let path = cx.path(name)?;
            if path.points.is_empty() {
                return None;
            }
            let u = if path.cyclic { offset_factor.rem_euclid(1.0) } else { offset_factor.clamp(0.0, 1.0) };
            let mut on = curve * Affine3A::from_translation(path.at(u).0);
            if *use_curve_follow {
                // from sample to sample the owner turns evenly, also around the corner of a polygon
                let s = u * path.length();
                let i = path.lengths.partition_point(|l| *l <= s).clamp(1, (path.lengths.len() - 1).max(1)) - 1;
                let turn = |i: usize| axes_rotation(path.tangents[i], path.normals[i], forward_axis.vec(), up_axis.vec());
                let mut q = turn(i)?;
                if let [a, b] = path.lengths[i..(i + 2).min(path.lengths.len())] {
                    q = q.slerp(turn((i + 1) % path.points.len())?, ((s - a) / (b - a).max(1e-20)).clamp(0.0, 1.0));
                }
                on.matrix3 = curve.matrix3 * Mat3A::from_quat(q);
            }
            // the curve's scale moves the owner but does not make it bigger
            let size = column_lengths(&m.matrix3);
            m = on * m;
            m.matrix3 = scale_columns(&m.matrix3, size);
        }
        // the result is a place in the world, whatever the owner's space
        ChildOf { target: t, subtarget, inverse_matrix } => return Some(target(t, subtarget)? * Affine3A::from_mat4(*inverse_matrix) * m),
        Floor { target: t, subtarget, offset } => {
            let to = target(t, subtarget)?;
            // the target's own XY plane, seen from its place
            m.translation.z = m.translation.z.max(to.translation.z + offset);
        }
        Shrinkwrap { target: t, distance, wrap_mode } => {
            let name = t.as_deref()?;
            let (tw, _) = cx.target(name, "", 0.0)?;
            let w = own.from(c.owner_space, m);
            let local = tw.inverse().transform_point3(w.translation.into());
            let (p, n) = cx.nearest(name, local)?;
            // stay on the side it is on; the distance counts in the target's units, as in Blender
            let outside = (local - p).dot(n);
            let straight = (local - p).try_normalize().unwrap_or(n);
            let out = if outside < 0.0 { -straight } else { straight };
            let away = match wrap_mode {
                WrapSide::OnSurface => straight,
                WrapSide::Inside if outside < -*distance => return None,
                WrapSide::Inside => -out,
                WrapSide::Outside if outside > *distance => return None,
                WrapSide::Outside | WrapSide::OutsideSurface => out,
                WrapSide::AboveSurface => n,
            };
            let mut out = w;
            out.translation = tw.transform_point3(p + away * *distance).into();
            return Some(out);
        }
        Ik { .. } => return None,
    }
    Some(own.from(c.owner_space, m))
}

/// Of the two sets of angles that give the same rotation, the smaller one.
pub(crate) fn small_euler(q: Quat, order: RotationMode) -> Vec3 {
    quat_to_euler_near(q, order, Vec3::ZERO)
}
/// The angles a (perhaps sheared) matrix has as it is, in the turn nearest to `near`.
pub(crate) fn matrix_euler(m: &Mat3A, order: RotationMode, near: Vec3) -> Vec3 {
    let (o, i) = order.order();
    let m = Mat3::from_cols(m.x_axis.normalize_or_zero().into(), m.y_axis.normalize_or_zero().into(), m.z_axis.normalize_or_zero().into());
    let (a, _, c) = m.to_euler(o);
    // with shear it matters where the middle angle is read: in the column of the axis that turns first
    let first = m.col(i[2]);
    let b = (if (i[2] + 1) % 3 == i[1] { -first[i[0]] } else { first[i[0]] }).atan2(first[i[2]].hypot(first[i[1]]));
    let (mut e, mut f) = (Vec3::ZERO, Vec3::ZERO);
    use std::f32::consts::{PI, TAU};
    for (k, x, y) in [(i[0], a, a + PI), (i[1], b, PI - b), (i[2], c, c + PI)] {
        (e[k], f[k]) = (x, (y + PI).rem_euclid(TAU) - PI);
    }
    let e = if f.abs().element_sum() < e.abs().element_sum() { f } else { e };
    // exactly half a turn away is near enough
    e + ((near - e) / TAU * 0.9999).round() * TAU
}
fn limit(v: f32, min: Option<f32>, max: Option<f32>) -> f32 {
    let v = min.map_or(v, |m| v.max(m));
    max.map_or(v, |m| v.min(m))
}
/// Limits on a circle: an angle outside goes to the nearer end.
fn limit_angle(a: f32, min: Option<f32>, max: Option<f32>) -> f32 {
    use std::f32::consts::{PI, TAU};
    let wrap = |a: f32| (a + PI).rem_euclid(TAU) - PI;
    match (min, max) {
        (Some(lo), Some(hi)) if hi <= lo => lo,
        (Some(lo), Some(hi)) => {
            if hi - lo >= TAU {
                return a;
            }
            // the turn that puts the angle inside, or nearest to, the allowed range
            let mid = (lo + hi) * 0.5;
            let a = mid + wrap(a - mid);
            a.clamp(lo, hi)
        }
        _ => limit(a, min, max),
    }
}

// ---------------------------------------------------------------- matrices

fn linear(matrix3: Mat3A) -> Affine3A {
    Affine3A { matrix3, translation: Vec3A::ZERO }
}
pub(crate) fn column_lengths(m: &Mat3A) -> Vec3 {
    vec3(m.x_axis.length(), m.y_axis.length(), m.z_axis.length())
}
/// The same directions with new lengths.
fn scale_columns(m: &Mat3A, s: Vec3) -> Mat3A {
    let d = |c: Vec3A, fallback: Vec3A, s: f32| c.normalize_or(fallback) * s;
    Mat3A::from_cols(d(m.x_axis, Vec3A::X, s.x), d(m.y_axis, Vec3A::Y, s.y), d(m.z_axis, Vec3A::Z, s.z))
}
/// A copied transform and the own one together.
fn mix(mode: MixMode, target: &Affine3A, own: &Affine3A) -> Affine3A {
    let (first, second) = match mode {
        MixMode::Replace => return *target,
        MixMode::BeforeFull => return *target * *own,
        MixMode::AfterFull => return *own * *target,
        MixMode::Add | MixMode::Before | MixMode::BeforeSplit => (target, own),
        MixMode::After | MixMode::AfterSplit => (own, target),
    };
    let ((la, ra, sa), (lb, rb, sb)) = (square(first), square(second));
    let place = if matches!(mode, MixMode::BeforeSplit | MixMode::AfterSplit) { la + lb } else { first.transform_point3(lb) };
    Affine3A::from_scale_rotation_translation(sa * sb, ra * rb, place)
}
/// Location, rotation, scale; fine with shear, mirroring and zero size.
pub(crate) fn split(m: &Affine3A) -> (Vec3, Quat, Vec3) {
    let mut s = column_lengths(&m.matrix3);
    let mut r = m.matrix3;
    if r.determinant() < 0.0 {
        (s, r) = (-s, r * -1.0);
    }
    let r = scale_columns(&r, Vec3::ONE);
    // zero-size axes leave a gap: fill it from the others
    let r = if s.abs().min_element() < 1e-9 { orthonormal(r, s.abs()) } else { r };
    (m.translation.into(), Quat::from_mat3a(&r).normalize(), s)
}
/// Location, rotation and scale after taking out shear, with the Y axis kept as it is.
fn square(m: &Affine3A) -> (Vec3, Quat, Vec3) {
    split(&Affine3A { matrix3: unshear(m.matrix3), translation: m.translation })
}
fn orthonormal(r: Mat3A, s: Vec3) -> Mat3A {
    let ok = |i: usize| s[i] >= 1e-9;
    match (ok(0), ok(1), ok(2)) {
        (false, true, true) => Mat3A::from_cols(r.y_axis.cross(r.z_axis).normalize_or(Vec3A::X), r.y_axis, r.z_axis),
        (true, false, true) => Mat3A::from_cols(r.x_axis, r.z_axis.cross(r.x_axis).normalize_or(Vec3A::Y), r.z_axis),
        (true, true, false) => Mat3A::from_cols(r.x_axis, r.y_axis, r.x_axis.cross(r.y_axis).normalize_or(Vec3A::Z)),
        (true, _, _) => Mat3A::from_quat(Quat::from_rotation_arc(Vec3::X, r.x_axis.into())),
        (_, true, _) => Mat3A::from_quat(Quat::from_rotation_arc(Vec3::Y, r.y_axis.into())),
        (_, _, true) => Mat3A::from_quat(Quat::from_rotation_arc(Vec3::Z, r.z_axis.into())),
        _ => Mat3A::IDENTITY,
    }
}
fn invert(m: Mat3A) -> Mat3A {
    if m.determinant().abs() > 1e-18 { m.inverse() } else { Mat3A::ZERO }
}
/// The pure rotation nearest to a matrix (what is left after taking out scale and shear).
pub(crate) fn polar(m: Mat3A) -> Mat3A {
    let det = m.determinant();
    if det.abs() < 1e-12 || !det.is_finite() {
        return Mat3A::from_quat(split(&linear(m)).1);
    }
    let mut q = m * (det.signum() / det.abs().cbrt());
    for _ in 0..24 {
        let next = (q + q.inverse().transpose()) * 0.5;
        let done = (next.x_axis - q.x_axis).length_squared() + (next.y_axis - q.y_axis).length_squared() + (next.z_axis - q.z_axis).length_squared() < 1e-13;
        q = next;
        if done {
            break;
        }
    }
    q
}
/// Make the axes perpendicular again: Y stays, X and Z give way equally, the volume stays.
fn unshear(m: Mat3A) -> Mat3A {
    let y = m.y_axis.normalize_or_zero();
    let (x, z) = (m.x_axis - y * m.x_axis.dot(y), m.z_axis - y * m.z_axis.dot(y));
    let (lx, lz) = (x.length(), z.length());
    if lx < 1e-9 || lz < 1e-9 || y == Vec3A::ZERO {
        return m;
    }
    let (u, w) = (x / lx, z / lz);
    let (a, b) = ((u + w).normalize_or_zero(), (u - w).normalize_or_zero());
    let k = u.cross(w).length().sqrt() * std::f32::consts::FRAC_1_SQRT_2;
    Mat3A::from_cols((a + b) * (lx * k), m.y_axis, (a - b) * (lz * k))
}
/// Shortest rotation from one direction to another.
fn swing(from: Vec3A, to: Vec3) -> Option<Mat3A> {
    let (a, b) = (Vec3::from(from).try_normalize()?, to.try_normalize()?);
    Some(Mat3A::from_quat(Quat::from_rotation_arc(a, b)))
}
fn side_axis(track: Vec3) -> Vec3 {
    if track.z.abs() > 0.5 { Vec3::Y } else { Vec3::Z }
}
/// Rotation that puts local axis `forward` on `dir` and local `up` as near as possible to `towards`.
fn axes_rotation(dir: Vec3, towards: Vec3, forward: Vec3, up: Vec3) -> Option<Quat> {
    let d = dir.try_normalize()?;
    let up = if up.dot(forward).abs() > 0.5 { side_axis(forward) } else { up };
    let u = (towards - d * towards.dot(d)).try_normalize().unwrap_or_else(|| d.any_orthonormal_vector());
    let from = Mat3::from_cols(forward, up, forward.cross(up));
    let to = Mat3::from_cols(d, u, d.cross(u));
    Some(Quat::from_mat3(&(to * from.transpose())).normalize())
}
/// `t` of the way from `a` to `b`; turning takes the short way, scale and shear go straight.
pub(crate) fn blend(a: &Affine3A, b: &Affine3A, t: f32) -> Affine3A {
    if t >= 1.0 {
        return *b;
    }
    if t <= 0.0 {
        return *a;
    }
    let (ra, rb) = (polar(a.matrix3), polar(b.matrix3));
    let (sa, sb) = (ra.transpose() * a.matrix3, rb.transpose() * b.matrix3);
    let q = Quat::from_mat3a(&ra).slerp(Quat::from_mat3a(&rb), t);
    Affine3A { matrix3: Mat3A::from_quat(q) * (sa * (1.0 - t) + sb * t), translation: a.translation.lerp(b.translation, t) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn polar_finds_the_rotation_inside() {
        let q = Quat::from_euler(EulerRot::XYZ, 0.4, -1.2, 2.0);
        let s = Mat3A::from_cols(Vec3A::new(2.0, 0.1, 0.0), Vec3A::new(0.1, 0.5, 0.2), Vec3A::new(0.0, 0.2, 1.0));
        let r = polar(Mat3A::from_quat(q) * s);
        assert!(r.abs_diff_eq(Mat3A::from_quat(q), 1e-5), "{r}");
        assert!(polar(Mat3A::ZERO).is_finite());
        assert!(split(&Affine3A::from_scale(vec3(1.0, 0.0, 2.0))).1.is_normalized());
    }
}
