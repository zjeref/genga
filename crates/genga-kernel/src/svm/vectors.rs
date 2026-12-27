//! Nodes about the surface itself: what a program can ask about it, normals, tangents, spaces.

use super::{image, input, maths::safe_normalize};
use crate::{math::*, shade::*};

/// How far Bump looks to the side. `width` in hundredths of a pixel.
#[inline(always)]
fn bump_step(s: &ShadeInput, width: u32) -> f32 {
    // below this, differences drown in rounding errors
    let least = 2e-5 + 1e-5 * s.position.map(abs).max_component();
    max(s.footprint * width as f32 * 0.01, least)
}
/// World-space offset number 1 or 2 (0 = none).
#[inline(always)]
fn aside(s: &ShadeInput, shift: u32) -> V3 {
    let which = shift & 3;
    if which == 0 {
        return V3::ZERO;
    }
    let (t, b) = s.geo_normal.frame();
    (if which == 1 { t } else { b }) * bump_step(s, shift >> 2)
}
/// The step for coordinates stored in the mesh (UV, Generated): on back sides Blender sees them mirrored,
/// so what stands out in front is a dent from behind.
#[inline(always)]
fn stored(s: &ShadeInput, d: V3) -> V3 {
    if s.backfacing != 0.0 { -d } else { d }
}
/// UV change for a world-space step along the surface.
#[inline(always)]
fn uv_step(s: &ShadeInput, d: V3) -> V3 {
    let d = stored(s, d);
    v3(d.dot(s.grad_u), d.dot(s.grad_v), 0.0)
}
#[inline(always)]
pub fn input3(s: &ShadeInput, which: u32, shift: u32) -> V3 {
    let d = aside(s, shift);
    match which {
        input::POSITION => s.position + d,
        input::NORMAL => s.normal,
        input::GEO_NORMAL => s.geo_normal,
        input::INCOMING => s.incoming,
        input::TANGENT => s.tangent,
        input::UV => v3(s.uv.x, s.uv.y, 0.0) + uv_step(s, d),
        input::COLOR => s.color.xyz(),
        input::OBJECT_POSITION => s.object_position + s.world_to_object.vector(d),
        input::OBJECT_NORMAL => s.object_normal,
        input::GENERATED => s.generated + s.world_to_object.vector(stored(s, d)) * s.generated_scale,
        input::CAMERA_POSITION => s.camera_position + to_camera(s, d),
        input::WINDOW => v3(s.window.x, s.window.y, 0.0),
        input::REFLECTION => s.incoming.reflect(s.normal),
        input::PARAMETRIC => v3(s.barycentric.x, s.barycentric.y, 0.0),
        input::OBJECT_LOCATION => v3(s.object_to_world.r[0].w, s.object_to_world.r[1].w, s.object_to_world.r[2].w),
        input::OBJECT_COLOR => s.object_color.xyz(),
        _ => safe_normalize(s.camera_position),
    }
}
#[inline(always)]
pub fn input1(s: &ShadeInput, which: u32) -> f32 {
    match which {
        input::COLOR_ALPHA => s.color.w,
        input::OBJECT_ALPHA => s.object_color.w,
        input::OBJECT_INDEX => s.object_index,
        input::MATERIAL_INDEX => s.material_index,
        input::OBJECT_RANDOM => s.object_random,
        input::ISLAND_RANDOM => s.random_per_island,
        input::PARTICLE_AGE => s.particle_age,
        input::BACKFACING => s.backfacing,
        input::POINTINESS => s.pointiness,
        input::VIEW_DEPTH => s.camera_position.z,
        input::VIEW_DISTANCE => s.camera_position.length(),
        input::RAY_LENGTH => s.ray_length,
        input::RAY_DEPTH => s.ray_depth,
        input::SECONDS => s.time,
        input::FRAME => s.frame,
        bit => (s.ray >> (bit & 31) & 1) as f32,
    }
}

/// World vector to camera space (+Z in front).
#[inline(always)]
fn to_camera(s: &ShadeInput, d: V3) -> V3 {
    v3(d.dot(s.camera_right), d.dot(s.camera_up), d.dot(s.camera_right.cross(s.camera_up)) * -1.0)
}
#[inline(always)]
fn from_camera(s: &ShadeInput, d: V3) -> V3 {
    s.camera_right * d.x + s.camera_up * d.y - s.camera_right.cross(s.camera_up) * d.z
}
pub const WORLD: u32 = 0;
pub const OBJECT: u32 = 1;
pub const CAMERA: u32 = 2;
/// Vector Transform; `p` = kind (vector, point, normal) | from << 2 | to << 4.
#[inline(always)]
pub fn change_space(s: &ShadeInput, p: u32, v: V3) -> V3 {
    let (kind, from, to) = (p & 3, p >> 2 & 3, p >> 4 & 3);
    let point = kind == 1;
    let world = match from {
        OBJECT => match kind {
            0 => s.object_to_world.vector(v),
            1 => s.object_to_world.point(v),
            _ => s.world_to_object.transpose_vector(v),
        },
        CAMERA => if point { s.position + from_camera(s, v - s.camera_position) } else { from_camera(s, v) },
        _ => v,
    };
    let r = match to {
        OBJECT => match kind {
            0 => s.world_to_object.vector(world),
            1 => s.world_to_object.point(world),
            _ => s.object_to_world.transpose_vector(world),
        },
        CAMERA => if point { s.camera_position + to_camera(s, world - s.position) } else { to_camera(s, world) },
        _ => world,
    };
    if kind == 2 { safe_normalize(r) } else { r }
}

/// Rotation about X, then Y, then Z. Returns the rows.
#[inline(always)]
fn euler(r: V3) -> [V3; 3] {
    let (sx, sy, sz) = (sin(r.x), sin(r.y), sin(r.z));
    let (cx, cy, cz) = (cos(r.x), cos(r.y), cos(r.z));
    [v3(cy * cz, sx * sy * cz - cx * sz, cx * sy * cz + sx * sz), v3(cy * sz, sx * sy * sz + cx * cz, cx * sy * sz - sx * cz), v3(-sy, sx * cy, cx * cy)]
}
#[inline(always)]
fn apply(m: &[V3; 3], v: V3) -> V3 {
    v3(m[0].dot(v), m[1].dot(v), m[2].dot(v))
}
#[inline(always)]
fn apply_inverse(m: &[V3; 3], v: V3) -> V3 {
    m[0] * v.x + m[1] * v.y + m[2] * v.z
}
/// Mapping node: point, texture, vector, normal.
#[inline(always)]
pub fn mapping(kind: u32, v: V3, location: V3, rotation: V3, scale: V3) -> V3 {
    let m = euler(rotation);
    let div = |a: V3, b: V3| v3(super::maths::div(a.x, b.x), super::maths::div(a.y, b.y), super::maths::div(a.z, b.z));
    match kind {
        0 => apply(&m, v * scale) + location,
        1 => div(apply_inverse(&m, v - location), scale),
        2 => apply(&m, v * scale),
        3 => safe_normalize(apply(&m, div(v, scale))),
        // not normalized: for the compiler, to find the matrix
        _ => apply(&m, div(v, scale)),
    }
}
/// Vector Rotate: `kind` 0 = about `axis`, 1 = Euler angles in `axis`, 2 = the same backwards.
#[inline(always)]
pub fn rotate(kind: u32, v: V3, center: V3, axis: V3, angle: f32) -> V3 {
    let d = v - center;
    center
        + match kind {
            0 => {
                let l = axis.length();
                if l == 0.0 {
                    d
                } else {
                    let k = axis / l;
                    d * cos(angle) + k.cross(d) * sin(angle) + k * (k.dot(d) * (1.0 - cos(angle)))
                }
            }
            1 => apply(&euler(axis), d),
            _ => apply_inverse(&euler(axis), d),
        }
}

/// Bump mapping on a surface without parametrization (Morten Mikkelsen, 2010): the height here and at
/// two points beside it tilts the normal. `p` = filter width | invert << 15.
#[inline(always)]
pub fn bump(s: &ShadeInput, n: V3, strength: f32, distance: f32, h: f32, h1: f32, h2: f32, p: u32) -> V3 {
    let step = bump_step(s, p & 0x7fff);
    let (t, b) = s.geo_normal.frame();
    let (rx, ry) = (b.cross(n), n.cross(t));
    let det = t.dot(rx);
    let slope = (rx * (h1 - h) + ry * (h2 - h)) / step;
    let distance = if p & 0x8000 != 0 { -distance } else { distance };
    let r = n * abs(det) - slope * (distance * copysign(1.0, det));
    let r = if r.is_finite() && r.length_sq() > 0.0 { r.normalize() } else { n };
    n.lerp(r, max(strength, 0.0)).normalize()
}
/// Normal Map: `space` tangent, object, world; the Blender variants flip Y and Z.
#[inline(always)]
pub fn normal_map(s: &ShadeInput, p: u32, strength: f32, c: V3) -> V3 {
    let v = c * 2.0 - V3::ONE;
    let strength = max(strength, 0.0);
    let side = if s.backfacing != 0.0 { -1.0 } else { 1.0 };
    let space = p & 7;
    if space == 0 {
        if s.tangent.is_zero() {
            return s.normal;
        }
        // in object space, so that stretched objects match
        let n = s.object_normal * side;
        let t = s.world_to_object.vector(s.tangent);
        let t = (t - n * n.dot(t)).normalize();
        let b = s.object_normal.cross(t) * s.tangent_sign;
        let y = if p & 8 != 0 { -v.y } else { v.y };
        // strength turns the vector towards straight up without shortening it to nothing
        let r = t * (v.x * strength) + b * (y * strength) + n * mix(1.0, v.z, saturate(strength));
        let r = s.world_to_object.transpose_vector(r) * side;
        return if r.length_sq() > 0.0 { r.normalize() } else { s.normal };
    }
    let v = if space > 2 { v3(v.x, -v.y, -v.z) } else { v };
    let world = safe_normalize(if space == 1 || space == 3 { s.world_to_object.transpose_vector(v) } else { v });
    let r = s.normal.lerp(world * side, strength);
    if r.length_sq() > 1e-12 { r.normalize() } else { s.normal }
}

/// Reflected share of light at a boundary between two clear materials; `eta` = inside / outside.
#[inline(always)]
pub fn fresnel(cos: f32, eta: f32) -> f32 {
    let c = abs(cos);
    let g = eta * eta - 1.0 + c * c;
    if g <= 0.0 {
        return 1.0;
    }
    let g = sqrt(g);
    let a = (g - c) / (g + c);
    let b = (c * (g + c) - 1.0) / (c * (g - c) + 1.0);
    0.5 * a * a * (1.0 + b * b)
}
#[inline(always)]
pub fn layer_weight(s: &ShadeInput, blend: f32, n: V3, facing: bool) -> f32 {
    let cos = n.dot(s.incoming);
    if !facing {
        let e = max(1.0 - blend, 1e-5);
        return fresnel(cos, if s.backfacing != 0.0 { e } else { 1.0 / e });
    }
    let b = clamp(blend, 0.0, 1.0 - 1e-5);
    1.0 - if b == 0.5 { abs(cos) } else { powf(abs(cos), if b < 0.5 { 2.0 * b } else { 0.5 / (1.0 - b) }) }
}

/// Tangent node: `p` 0 1 2 = around the X, Y, Z axis of the object, 3 = along U. Bit 2: from `Generated`.
#[inline(always)]
pub fn tangent(s: &ShadeInput, p: u32) -> V3 {
    let g = s.generated - V3::splat(0.5);
    let t = match p {
        0 => v3(0.0, -g.z, g.y),
        1 => v3(-g.z, 0.0, g.x),
        2 => v3(-g.y, g.x, 0.0),
        _ => s.world_to_object.vector(s.tangent),
    };
    // Blender brings tangents to the world the way it does normals
    let t = safe_normalize(s.world_to_object.transpose_vector(t));
    let n = s.normal;
    safe_normalize(t - n * n.dot(t))
}
/// Anisotropic Rotation: turn a tangent around the normal, `turn` = 1 is a full circle.
#[inline(always)]
pub fn turn(t: V3, n: V3, turn: f32) -> V3 {
    let a = turn * TAU;
    t * cos(a) + n.cross(t) * sin(a) + n * (n.dot(t) * (1.0 - cos(a)))
}

/// Image Texture projected from a box, a sphere or a tube around the object. `p`: filter, extend, 1 <<
/// 6 alpha, projection << 7 (1 box, 2 sphere, 3 tube).
#[inline(always)]
pub unsafe fn project_image(d: &image::ImageDesc, s: &ShadeInput, v: V3, p: u32, blend: f32) -> V4 {
    let (filter, extend) = (p & 7, image::extend_of(p));
    let look = |u: f32, v: f32| unsafe { image::sample(d, v2(u, v), s.footprint_uv, filter, extend) };
    if p >> 7 & 3 != 1 {
        let q = v * 2.0 - V3::ONE;
        let around = if q.x == 0.0 && q.y == 0.0 { 0.0 } else { (1.0 - atan2(q.x, q.y) / PI) * 0.5 };
        let l = q.length();
        let up = if p >> 7 & 3 == 3 { v.z } else if l > 0.0 { 1.0 - acos(q.z / l) / PI } else { 0.0 };
        return look(around, up);
    }
    // Near a corner all three sides mix in proportion to how much the normal leans to them; elsewhere only
    // the two strongest do, fading over a band of width `blend`.
    let n = s.object_normal;
    let a = n.map(abs);
    let a = a / max(a.x + a.y + a.z, 1e-9);
    let blend = clamp(blend, 1e-6, 1.0);
    let least = min(a.x, min(a.y, a.z));
    let corner = (1.0 - blend) / (3.0 - blend);
    let w = if least > corner {
        a.map(|a| (a - corner) / (1.0 - 3.0 * corner))
    } else {
        a.map(|a| saturate((a / (1.0 - least) - 0.5) / blend + 0.5))
    };
    let mut c = v4(0.0, 0.0, 0.0, 0.0);
    if w.x > 0.0 {
        c += look(if n.x < 0.0 { 1.0 - v.y } else { v.y }, v.z) * w.x;
    }
    if w.y > 0.0 {
        c += look(if n.y > 0.0 { 1.0 - v.x } else { v.x }, v.z) * w.y;
    }
    if w.z > 0.0 {
        c += look(if n.z > 0.0 { 1.0 - v.y } else { v.y }, v.x) * w.z;
    }
    c
}
