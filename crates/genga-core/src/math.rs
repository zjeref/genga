//! Maths helpers on top of `glam`, including Blender's Euler conventions.

pub use glam::{Affine3A, EulerRot, Mat3, Mat3A, Mat4, Quat, UVec2, Vec2, Vec3, Vec3A, Vec4, vec2, vec3, vec4};
use serde::{Deserialize, Serialize};

/// Blender rotation modes. `Xyz` means: rotate about X, then Y, then Z (world axes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RotationMode {
    #[default]
    Xyz,
    Xzy,
    Yxz,
    Yzx,
    Zxy,
    Zyx,
    Quaternion,
    AxisAngle,
}

impl RotationMode {
    /// The glam order whose intrinsic composition equals Blender's extrinsic one, plus which
    /// component of our (x, y, z) goes first, second, third.
    pub fn order(self) -> (EulerRot, [usize; 3]) {
        match self {
            RotationMode::Xzy => (EulerRot::YZX, [1, 2, 0]),
            RotationMode::Yxz => (EulerRot::ZXY, [2, 0, 1]),
            RotationMode::Yzx => (EulerRot::XZY, [0, 2, 1]),
            RotationMode::Zxy => (EulerRot::YXZ, [1, 0, 2]),
            RotationMode::Zyx => (EulerRot::XYZ, [0, 1, 2]),
            _ => (EulerRot::ZYX, [2, 1, 0]),
        }
    }
}

/// Euler angles (radians) to quaternion, in Blender's order.
pub fn euler_to_quat(e: Vec3, mode: RotationMode) -> Quat {
    let (o, i) = mode.order();
    Quat::from_euler(o, e[i[0]], e[i[1]], e[i[2]])
}

/// Quaternion to Euler angles (radians), in Blender's order.
pub fn quat_to_euler(q: Quat, mode: RotationMode) -> Vec3 {
    let (o, i) = mode.order();
    let (a, b, c) = q.normalize().to_euler(o);
    let mut e = Vec3::ZERO;
    e[i[0]] = a;
    e[i[1]] = b;
    e[i[2]] = c;
    e
}

/// Like [`quat_to_euler`] but picks the equivalent angles nearest to `near` (no 360 degree jumps
/// between keyframes).
pub fn quat_to_euler_near(q: Quat, mode: RotationMode, near: Vec3) -> Vec3 {
    use std::f32::consts::{PI, TAU};
    let wrap = |v: Vec3| Vec3::from_array(std::array::from_fn(|k| v[k] + ((near[k] - v[k]) / TAU).round() * TAU));
    let a = wrap(quat_to_euler(q, mode));
    // the other solution: flip outer axes by 180 and mirror the middle one
    let mid = mode.order().1[1];
    let e = quat_to_euler(q, mode);
    let mut b = e + Vec3::splat(PI);
    b[mid] = PI - e[mid];
    let b = wrap(b);
    if (a - near).abs().element_sum() <= (b - near).abs().element_sum() { a } else { b }
}

/// Rotation that points local `-Z` along `dir` with local `+Y` as close to world up as possible:
/// how a camera or spot light looks at something.
pub fn look_rotation(dir: Vec3) -> Quat {
    track_rotation(dir, Vec3::NEG_Z, Vec3::Y)
}

/// Rotation that maps local axis `track` onto `dir` and keeps local axis `up` towards world +Z.
pub fn track_rotation(dir: Vec3, track: Vec3, up: Vec3) -> Quat {
    let d = dir.normalize_or(Vec3::NEG_Z);
    let world_up = if d.z.abs() > 0.9999 { if d.z > 0.0 { Vec3::NEG_Y } else { Vec3::Y } } else { Vec3::Z };
    let right = d.cross(world_up).normalize();
    let u = right.cross(d);
    let from = Mat3::from_cols(track.cross(up), up, -track);
    let to = Mat3::from_cols(right, u, -d);
    Quat::from_mat3(&(to * from.transpose())).normalize()
}

/// Split a matrix into location, rotation, scale. Negative determinants flip X.
pub fn decompose(m: &Mat4) -> (Vec3, Quat, Vec3) {
    let (s, r, t) = m.to_scale_rotation_translation();
    (t, r.normalize(), s)
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Small, fast, seedable random numbers (PCG32). Same seed, same scene: renders and scatters must
/// be repeatable, so nothing in Genga uses system randomness.
#[derive(Clone, Debug)]
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x853c_49e6_748f_ea9b);
        r.next_u32();
        r
    }
    pub fn next_u32(&mut self) -> u32 {
        let s = self.0;
        self.0 = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let x = (((s >> 18) ^ s) >> 27) as u32;
        x.rotate_right((s >> 59) as u32)
    }
    /// 0 <= x < 1
    pub fn f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16777216.0)
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f32()
    }
    pub fn index(&mut self, n: usize) -> usize {
        ((self.next_u32() as u64 * n as u64) >> 32) as usize
    }
    pub fn unit_vec3(&mut self) -> Vec3 {
        let z = self.range(-1.0, 1.0);
        let a = self.range(0.0, std::f32::consts::TAU);
        let r = (1.0 - z * z).max(0.0).sqrt();
        vec3(r * a.cos(), r * a.sin(), z)
    }
}

/// Axis-aligned box. `Aabb::EMPTY` grows to fit whatever is added.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}
impl Default for Aabb {
    fn default() -> Self {
        Self::EMPTY
    }
}
impl Aabb {
    pub const EMPTY: Aabb = Aabb { min: Vec3::INFINITY, max: Vec3::NEG_INFINITY };
    pub fn new(min: Vec3, max: Vec3) -> Self {
        Aabb { min, max }
    }
    pub fn from_points<'a>(it: impl IntoIterator<Item = &'a Vec3>) -> Self {
        let mut b = Self::EMPTY;
        for p in it {
            b.add(*p);
        }
        b
    }
    pub fn is_empty(&self) -> bool {
        !(self.min.x <= self.max.x && self.min.y <= self.max.y && self.min.z <= self.max.z)
    }
    pub fn add(&mut self, p: Vec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }
    pub fn union(&self, o: &Aabb) -> Aabb {
        Aabb { min: self.min.min(o.min), max: self.max.max(o.max) }
    }
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    pub fn size(&self) -> Vec3 {
        if self.is_empty() { Vec3::ZERO } else { self.max - self.min }
    }
    pub fn radius(&self) -> f32 {
        self.size().length() * 0.5
    }
    pub fn corners(&self) -> [Vec3; 8] {
        std::array::from_fn(|i| {
            vec3(
                if i & 1 == 0 { self.min.x } else { self.max.x },
                if i & 2 == 0 { self.min.y } else { self.max.y },
                if i & 4 == 0 { self.min.z } else { self.max.z },
            )
        })
    }
    pub fn transformed(&self, m: &Affine3A) -> Aabb {
        if self.is_empty() {
            return *self;
        }
        let mut b = Self::EMPTY;
        for c in self.corners() {
            b.add(m.transform_point3(c));
        }
        b
    }
    pub fn intersects(&self, o: &Aabb) -> bool {
        self.min.cmple(o.max).all() && self.max.cmpge(o.min).all()
    }
    pub fn contains(&self, p: Vec3) -> bool {
        p.cmpge(self.min).all() && p.cmple(self.max).all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blender_xyz_euler_is_rz_ry_rx() {
        let e = vec3(0.3, -0.7, 1.1);
        let want = Quat::from_rotation_z(1.1) * Quat::from_rotation_y(-0.7) * Quat::from_rotation_x(0.3);
        assert!(euler_to_quat(e, RotationMode::Xyz).abs_diff_eq(want, 1e-5));
    }
    #[test]
    fn every_euler_order_round_trips() {
        use RotationMode::*;
        for (m, axes) in [(Xyz, "xyz"), (Xzy, "xzy"), (Yxz, "yxz"), (Yzx, "yzx"), (Zxy, "zxy"), (Zyx, "zyx")] {
            let e = vec3(0.4, 0.2, -0.9);
            let q = euler_to_quat(e, m);
            let mut want = Quat::IDENTITY;
            for c in axes.chars() {
                want = match c {
                    'x' => Quat::from_rotation_x(e.x),
                    'y' => Quat::from_rotation_y(e.y),
                    _ => Quat::from_rotation_z(e.z),
                } * want;
            }
            assert!(q.abs_diff_eq(want, 1e-5) || q.abs_diff_eq(-want, 1e-5), "{m:?}");
            assert!(quat_to_euler(q, m).abs_diff_eq(e, 1e-4), "{m:?}");
        }
    }
    #[test]
    fn euler_near_does_not_jump() {
        let near = vec3(0.0, 0.0, 3.1);
        let q = Quat::from_rotation_z(3.2);
        assert!((quat_to_euler_near(q, RotationMode::Xyz, near).z - 3.2).abs() < 1e-3);
    }
    #[test]
    fn look_rotation_points_minus_z() {
        for d in [vec3(1.0, 2.0, -0.5), Vec3::Z, Vec3::NEG_Z, Vec3::X] {
            let q = look_rotation(d);
            assert!((q * Vec3::NEG_Z).abs_diff_eq(d.normalize(), 1e-4), "{d}");
        }
        assert!((look_rotation(Vec3::Y) * Vec3::Y).abs_diff_eq(Vec3::Z, 1e-4));
    }
}
