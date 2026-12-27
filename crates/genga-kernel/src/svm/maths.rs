//! Math, Vector Math and Map Range. Every operation has an answer for every input: divisions by zero
//! and roots of negative numbers give 0.

use crate::math::*;

/// Order of the "operation" property in `node_defs.txt`.
pub mod m {
    pub const ADD: u32 = 0;
    pub const SUBTRACT: u32 = 1;
    pub const MULTIPLY: u32 = 2;
    pub const DIVIDE: u32 = 3;
    pub const MULTIPLY_ADD: u32 = 4;
    pub const POWER: u32 = 5;
    pub const LOGARITHM: u32 = 6;
    pub const SQRT: u32 = 7;
    pub const INVERSE_SQRT: u32 = 8;
    pub const ABSOLUTE: u32 = 9;
    pub const EXPONENT: u32 = 10;
    pub const MINIMUM: u32 = 11;
    pub const MAXIMUM: u32 = 12;
    pub const LESS_THAN: u32 = 13;
    pub const GREATER_THAN: u32 = 14;
    pub const SIGN: u32 = 15;
    pub const COMPARE: u32 = 16;
    pub const SMOOTH_MIN: u32 = 17;
    pub const SMOOTH_MAX: u32 = 18;
    pub const ROUND: u32 = 19;
    pub const FLOOR: u32 = 20;
    pub const CEIL: u32 = 21;
    pub const TRUNC: u32 = 22;
    pub const FRACT: u32 = 23;
    pub const MODULO: u32 = 24;
    pub const FLOORED_MODULO: u32 = 25;
    pub const WRAP: u32 = 26;
    pub const SNAP: u32 = 27;
    pub const PINGPONG: u32 = 28;
    pub const SINE: u32 = 29;
    pub const COSINE: u32 = 30;
    pub const TANGENT: u32 = 31;
    pub const ARCSINE: u32 = 32;
    pub const ARCCOSINE: u32 = 33;
    pub const ARCTANGENT: u32 = 34;
    pub const ARCTAN2: u32 = 35;
    pub const SINH: u32 = 36;
    pub const COSH: u32 = 37;
    pub const TANH: u32 = 38;
    pub const RADIANS: u32 = 39;
    pub const DEGREES: u32 = 40;
    /// not in the menu, for the compiler
    pub const MIX: u32 = 41;
}

#[inline(always)]
pub fn div(a: f32, b: f32) -> f32 {
    if b != 0.0 { a / b } else { 0.0 }
}
#[inline(always)]
fn modulo(a: f32, b: f32) -> f32 {
    if b != 0.0 { a - b * trunc(a / b) } else { 0.0 }
}
#[inline(always)]
fn wrap(x: f32, lo: f32, hi: f32) -> f32 {
    let d = hi - lo;
    if d != 0.0 { x - d * floor((x - lo) / d) } else { lo }
}
/// Defined for negative bases when the exponent is a whole number.
#[inline(always)]
pub fn power(a: f32, b: f32) -> f32 {
    if b == 0.0 {
        1.0
    } else if a > 0.0 {
        powf(a, b)
    } else if a < 0.0 && b == trunc(b) {
        let r = powf(-a, b);
        if abs(modulo(b, 2.0)) == 1.0 { -r } else { r }
    } else {
        0.0
    }
}
#[inline(always)]
fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    if k != 0.0 {
        let h = max(k - abs(a - b), 0.0) / k;
        min(a, b) - h * h * h * k * (1.0 / 6.0)
    } else {
        min(a, b)
    }
}
#[inline(always)]
fn sign(x: f32) -> f32 {
    if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }
}
#[inline(always)]
fn sinh(x: f32) -> f32 {
    if abs(x) < 0.3 { x * (1.0 + x * x * (1.0 / 6.0) * (1.0 + x * x * 0.05)) } else { 0.5 * (exp(x) - exp(-x)) }
}
#[inline(always)]
fn tanh(x: f32) -> f32 {
    if abs(x) > 9.0 {
        return sign(x);
    }
    sinh(x) / (0.5 * (exp(x) + exp(-x)))
}

#[inline(always)]
pub fn math(kind: u32, a: f32, b: f32, c: f32) -> f32 {
    match kind {
        m::ADD => a + b,
        m::SUBTRACT => a - b,
        m::MULTIPLY => a * b,
        m::DIVIDE => div(a, b),
        m::MULTIPLY_ADD => a * b + c,
        m::POWER => power(a, b),
        m::LOGARITHM => if a > 0.0 && b > 0.0 { div(log2(a), log2(b)) } else { 0.0 },
        m::SQRT => safe_sqrt(a),
        m::INVERSE_SQRT => if a > 0.0 { rsqrt(a) } else { 0.0 },
        m::ABSOLUTE => abs(a),
        m::EXPONENT => exp(a),
        m::MINIMUM => min(a, b),
        m::MAXIMUM => max(a, b),
        m::LESS_THAN => (a < b) as u32 as f32,
        m::GREATER_THAN => (a > b) as u32 as f32,
        m::SIGN => sign(a),
        m::COMPARE => (abs(a - b) <= max(c, 1e-5)) as u32 as f32,
        m::SMOOTH_MIN => smooth_min(a, b, c),
        m::SMOOTH_MAX => -smooth_min(-a, -b, c),
        m::ROUND => floor(a + 0.5),
        m::FLOOR => floor(a),
        m::CEIL => ceil(a),
        m::TRUNC => trunc(a),
        m::FRACT => fract(a),
        m::MODULO => modulo(a, b),
        m::FLOORED_MODULO => if b != 0.0 { a - floor(a / b) * b } else { 0.0 },
        m::WRAP => wrap(a, c, b),
        m::SNAP => floor(div(a, b)) * b,
        m::PINGPONG => if b != 0.0 { abs(fract((a - b) / (b * 2.0)) * b * 2.0 - b) } else { 0.0 },
        m::SINE => sin(a),
        m::COSINE => cos(a),
        m::TANGENT => tan(a),
        m::ARCSINE => asin(a),
        m::ARCCOSINE => acos(a),
        m::ARCTANGENT => atan2(a, 1.0),
        m::ARCTAN2 => atan2(a, b),
        m::SINH => sinh(a),
        m::COSH => 0.5 * (exp(a) + exp(-a)),
        m::TANH => tanh(a),
        m::RADIANS => a * (PI / 180.0),
        m::DEGREES => a * (180.0 / PI),
        m::MIX => mix(a, b, c),
        _ => a,
    }
}

/// Order of the "operation" property, the ones that return a vector.
pub mod vm {
    pub const ADD: u32 = 0;
    pub const SUBTRACT: u32 = 1;
    pub const MULTIPLY: u32 = 2;
    pub const DIVIDE: u32 = 3;
    pub const MULTIPLY_ADD: u32 = 4;
    pub const CROSS_PRODUCT: u32 = 5;
    pub const PROJECT: u32 = 6;
    pub const REFLECT: u32 = 7;
    /// uses the X of the third operand as the refraction index
    pub const REFRACT: u32 = 8;
    pub const FACEFORWARD: u32 = 9;
    pub const NORMALIZE: u32 = 10;
    pub const ABSOLUTE: u32 = 11;
    pub const POWER: u32 = 12;
    pub const SIGN: u32 = 13;
    pub const MINIMUM: u32 = 14;
    pub const MAXIMUM: u32 = 15;
    pub const ROUND: u32 = 16;
    pub const FLOOR: u32 = 17;
    pub const CEIL: u32 = 18;
    pub const FRACTION: u32 = 19;
    pub const MODULO: u32 = 20;
    pub const WRAP: u32 = 21;
    pub const SNAP: u32 = 22;
    pub const SINE: u32 = 23;
    pub const COSINE: u32 = 24;
    pub const TANGENT: u32 = 25;
    /// a + (b - a) * c, clamped to 0..1
    pub const SATURATE: u32 = 26;
}
/// Unlike `V3::normalize`, nothing stays nothing.
#[inline(always)]
pub fn safe_normalize(v: V3) -> V3 {
    let l = v.length();
    if l != 0.0 { v / l } else { V3::ZERO }
}
#[inline(always)]
fn zip(a: V3, b: V3, f: impl Fn(f32, f32) -> f32) -> V3 {
    v3(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z))
}
#[inline(always)]
pub fn vector_math(kind: u32, a: V3, b: V3, c: V3) -> V3 {
    match kind {
        vm::ADD => a + b,
        vm::SUBTRACT => a - b,
        vm::MULTIPLY => a * b,
        vm::DIVIDE => zip(a, b, div),
        vm::MULTIPLY_ADD => a * b + c,
        vm::CROSS_PRODUCT => a.cross(b),
        vm::PROJECT => {
            let l = b.length_sq();
            if l != 0.0 { b * (a.dot(b) / l) } else { V3::ZERO }
        }
        vm::REFLECT => {
            let n = safe_normalize(b);
            a - n * (2.0 * n.dot(a))
        }
        vm::REFRACT => {
            let (n, eta) = (safe_normalize(b), c.x);
            let d = n.dot(a);
            let k = 1.0 - eta * eta * (1.0 - d * d);
            if k < 0.0 { V3::ZERO } else { a * eta - n * (eta * d + sqrt(k)) }
        }
        vm::FACEFORWARD => if c.dot(b) < 0.0 { a } else { -a },
        vm::NORMALIZE => safe_normalize(a),
        vm::ABSOLUTE => a.map(abs),
        vm::POWER => zip(a, b, power),
        vm::SIGN => a.map(sign),
        vm::MINIMUM => a.min(b),
        vm::MAXIMUM => a.max(b),
        vm::ROUND => a.map(|x| floor(x + 0.5)),
        vm::FLOOR => a.map(floor),
        vm::CEIL => a.map(ceil),
        vm::FRACTION => a.map(fract),
        vm::MODULO => zip(a, b, modulo),
        vm::WRAP => v3(wrap(a.x, c.x, b.x), wrap(a.y, c.y, b.y), wrap(a.z, c.z, b.z)),
        vm::SNAP => zip(a, b, |a, b| floor(div(a, b)) * b),
        vm::SINE => a.map(sin),
        vm::COSINE => a.map(cos),
        vm::TANGENT => a.map(tan),
        vm::SATURATE => a.map(saturate),
        _ => a,
    }
}

pub const DOT: u32 = 0;
pub const DISTANCE: u32 = 1;
pub const LENGTH: u32 = 2;
/// Rec.709 luminance: colour plugged into a number
pub const LUMINANCE: u32 = 3;
/// vector plugged into a number
pub const AVERAGE: u32 = 4;
#[inline(always)]
pub fn vector_to_float(kind: u32, a: V3, b: V3) -> f32 {
    match kind {
        DOT => a.dot(b),
        DISTANCE => (a - b).length(),
        LENGTH => a.length(),
        LUMINANCE => a.luminance(),
        _ => (a.x + a.y + a.z) * (1.0 / 3.0),
    }
}

/// `mode`: linear, stepped, smoothstep, smootherstep
#[inline(always)]
pub fn map_range(mode: u32, clamped: bool, x: f32, a: f32, b: f32, to_a: f32, to_b: f32, steps: f32) -> f32 {
    let t = div(x - a, b - a);
    let t = match mode {
        0 => t,
        1 => if steps > 0.0 { floor(t * (steps + 1.0)) / steps } else { 0.0 },
        2 => {
            let t = saturate(t);
            t * t * (3.0 - 2.0 * t)
        }
        _ => {
            let t = saturate(t);
            t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
        }
    };
    let r = to_a + t * (to_b - to_a);
    if clamped && mode < 2 { clamp(r, min(to_a, to_b), max(to_a, to_b)) } else { r }
}
