//! Small vector maths for the kernel. Everything is `#[inline(always)]` and branch-light; on the GPU
//! the scalar functions are single instructions.

use core::ops::*;

pub const PI: f32 = core::f32::consts::PI;
pub const TAU: f32 = core::f32::consts::TAU;
pub const INV_PI: f32 = core::f32::consts::FRAC_1_PI;

#[cfg(target_arch = "nvptx64")]
mod raw {
    use core::arch::asm;
    macro_rules! un { ($($name:ident $op:literal;)*) => {$(
        #[inline(always)] pub fn $name(x: f32) -> f32 { let r: f32; unsafe { asm!(concat!($op, " {r}, {x};"), r = out(reg32) r, x = in(reg32) x, options(pure, nomem, nostack)) }; r }
    )*}; }
    un! {
        sqrt "sqrt.approx.f32"; rsqrt "rsqrt.approx.f32"; sin "sin.approx.f32"; cos "cos.approx.f32";
        exp2 "ex2.approx.f32"; log2 "lg2.approx.f32"; floor "cvt.rmi.f32.f32"; ceil "cvt.rpi.f32.f32"; round "cvt.rni.f32.f32"; trunc "cvt.rzi.f32.f32"; abs "abs.f32";
    }
}
#[cfg(not(target_arch = "nvptx64"))]
mod raw {
    macro_rules! un { ($($name:ident)*) => {$( #[inline(always)] pub fn $name(x: f32) -> f32 { x.$name() } )*}; }
    un! { sqrt sin cos exp2 log2 floor ceil trunc abs }
    #[inline(always)] pub fn rsqrt(x: f32) -> f32 { 1.0 / x.sqrt() }
    #[inline(always)] pub fn round(x: f32) -> f32 { x.round_ties_even() }
}
pub use raw::*;

#[inline(always)] pub fn min(a: f32, b: f32) -> f32 { if a < b { a } else { b } }
#[inline(always)] pub fn max(a: f32, b: f32) -> f32 { if a > b { a } else { b } }
#[inline(always)] pub fn clamp(x: f32, lo: f32, hi: f32) -> f32 { min(max(x, lo), hi) }
#[inline(always)] pub fn saturate(x: f32) -> f32 { clamp(x, 0.0, 1.0) }
#[inline(always)] pub fn mix(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }
#[inline(always)] pub fn sqr(x: f32) -> f32 { x * x }
/// sqrt that treats tiny negative rounding errors as 0
#[inline(always)] pub fn safe_sqrt(x: f32) -> f32 { sqrt(max(x, 0.0)) }
#[inline(always)] pub fn exp(x: f32) -> f32 { exp2(x * core::f32::consts::LOG2_E) }
#[inline(always)] pub fn ln(x: f32) -> f32 { log2(x) * core::f32::consts::LN_2 }
/// x^y for x >= 0
#[inline(always)] pub fn powf(x: f32, y: f32) -> f32 { if x <= 0.0 { if y == 0.0 { 1.0 } else { 0.0 } } else { exp2(log2(x) * y) } }
#[inline(always)] pub fn fract(x: f32) -> f32 { x - floor(x) }
#[inline(always)] pub fn copysign(a: f32, s: f32) -> f32 { f32::from_bits((a.to_bits() & 0x7fff_ffff) | (s.to_bits() & 0x8000_0000)) }
#[inline(always)] pub fn smoothstep(a: f32, b: f32, x: f32) -> f32 { let t = saturate((x - a) / (b - a)); t * t * (3.0 - 2.0 * t) }
#[inline(always)] pub fn tan(x: f32) -> f32 { sin(x) / cos(x) }
/// error below 0.0003 rad; the same on every device
#[inline(always)]
pub fn atan2(y: f32, x: f32) -> f32 {
    let (ax, ay) = (abs(x), abs(y));
    let (mx, mn) = (max(ax, ay), min(ax, ay));
    if mx == 0.0 { return 0.0; }
    let a = mn / mx;
    let s = a * a;
    let mut r = ((-0.046496475 * s + 0.15931422) * s - 0.32762277) * s * a + a;
    if ay > ax { r = PI * 0.5 - r; }
    if x < 0.0 { r = PI - r; }
    copysign(r, y)
}
#[inline(always)] pub fn acos(x: f32) -> f32 { let x = clamp(x, -1.0, 1.0); atan2(safe_sqrt(1.0 - x * x), x) }
#[inline(always)] pub fn asin(x: f32) -> f32 { let x = clamp(x, -1.0, 1.0); atan2(x, safe_sqrt(1.0 - x * x)) }

#[repr(C)] #[derive(Clone, Copy, Debug, Default, PartialEq)] pub struct V2 { pub x: f32, pub y: f32 }
#[repr(C)] #[derive(Clone, Copy, Debug, Default, PartialEq)] pub struct V3 { pub x: f32, pub y: f32, pub z: f32 }
#[repr(C)] #[derive(Clone, Copy, Debug, Default, PartialEq)] pub struct V4 { pub x: f32, pub y: f32, pub z: f32, pub w: f32 }
#[inline(always)] pub const fn v2(x: f32, y: f32) -> V2 { V2 { x, y } }
#[inline(always)] pub const fn v3(x: f32, y: f32, z: f32) -> V3 { V3 { x, y, z } }
#[inline(always)] pub const fn v4(x: f32, y: f32, z: f32, w: f32) -> V4 { V4 { x, y, z, w } }

macro_rules! ops { ($t:ident, $($f:ident)+) => {
    impl Add for $t { type Output = $t; #[inline(always)] fn add(self, o: $t) -> $t { $t { $($f: self.$f + o.$f),+ } } }
    impl Sub for $t { type Output = $t; #[inline(always)] fn sub(self, o: $t) -> $t { $t { $($f: self.$f - o.$f),+ } } }
    impl Mul for $t { type Output = $t; #[inline(always)] fn mul(self, o: $t) -> $t { $t { $($f: self.$f * o.$f),+ } } }
    impl Mul<f32> for $t { type Output = $t; #[inline(always)] fn mul(self, s: f32) -> $t { $t { $($f: self.$f * s),+ } } }
    impl Mul<$t> for f32 { type Output = $t; #[inline(always)] fn mul(self, v: $t) -> $t { v * self } }
    impl Div<f32> for $t { type Output = $t; #[inline(always)] fn div(self, s: f32) -> $t { self * (1.0 / s) } }
    impl Div for $t { type Output = $t; #[inline(always)] fn div(self, o: $t) -> $t { $t { $($f: self.$f / o.$f),+ } } }
    impl Neg for $t { type Output = $t; #[inline(always)] fn neg(self) -> $t { $t { $($f: -self.$f),+ } } }
    impl AddAssign for $t { #[inline(always)] fn add_assign(&mut self, o: $t) { *self = *self + o; } }
    impl SubAssign for $t { #[inline(always)] fn sub_assign(&mut self, o: $t) { *self = *self - o; } }
    impl MulAssign for $t { #[inline(always)] fn mul_assign(&mut self, o: $t) { *self = *self * o; } }
    impl MulAssign<f32> for $t { #[inline(always)] fn mul_assign(&mut self, s: f32) { *self = *self * s; } }
    impl $t {
        #[inline(always)] pub const fn splat(s: f32) -> $t { $t { $($f: s),+ } }
        #[inline(always)] pub fn dot(self, o: $t) -> f32 { 0.0 $(+ self.$f * o.$f)+ }
        #[inline(always)] pub fn length_sq(self) -> f32 { self.dot(self) }
        #[inline(always)] pub fn length(self) -> f32 { sqrt(self.dot(self)) }
        #[inline(always)] pub fn normalize(self) -> $t { self * rsqrt(max(self.dot(self), 1e-30)) }
        #[inline(always)] pub fn lerp(self, o: $t, t: f32) -> $t { self + (o - self) * t }
        #[inline(always)] pub fn min(self, o: $t) -> $t { $t { $($f: min(self.$f, o.$f)),+ } }
        #[inline(always)] pub fn max(self, o: $t) -> $t { $t { $($f: max(self.$f, o.$f)),+ } }
        #[inline(always)] pub fn map(self, g: impl Fn(f32) -> f32) -> $t { $t { $($f: g(self.$f)),+ } }
        #[inline(always)] pub fn is_zero(self) -> bool { true $(&& self.$f == 0.0)+ }
    }
}; }
ops!(V2, x y);
ops!(V3, x y z);
ops!(V4, x y z w);
impl V3 {
    pub const ZERO: V3 = v3(0.0, 0.0, 0.0);
    pub const ONE: V3 = v3(1.0, 1.0, 1.0);
    #[inline(always)] pub fn cross(self, o: V3) -> V3 { v3(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x) }
    /// direction `self` mirrored at a surface with normal `n` (both pointing away from it)
    #[inline(always)] pub fn reflect(self, n: V3) -> V3 { n * (2.0 * self.dot(n)) - self }
    #[inline(always)] pub fn max_component(self) -> f32 { max(self.x, max(self.y, self.z)) }
    /// Rec.709 luminance
    #[inline(always)] pub fn luminance(self) -> f32 { self.x * 0.2126 + self.y * 0.7152 + self.z * 0.0722 }
    #[inline(always)] pub fn extend(self, w: f32) -> V4 { v4(self.x, self.y, self.z, w) }
    #[inline(always)] pub fn is_finite(self) -> bool { (self.x + self.y + self.z).is_finite() }
    /// two unit vectors that make a right-handed frame (t, b, self)
    #[inline(always)]
    pub fn frame(self) -> (V3, V3) {
        let s = copysign(1.0, self.z);
        let a = -1.0 / (s + self.z);
        let b = self.x * self.y * a;
        (v3(1.0 + s * self.x * self.x * a, s * b, -s * self.x), v3(b, s + self.y * self.y * a, -self.y))
    }
}
impl V4 {
    #[inline(always)] pub fn xyz(self) -> V3 { v3(self.x, self.y, self.z) }
}

/// Unit vector in 32 bits, right to 0.003 degrees.
#[inline(always)]
pub fn pack_dir(d: V3) -> u32 {
    let s = 1.0 / (abs(d.x) + abs(d.y) + abs(d.z));
    let (x, y) = (d.x * s, d.y * s);
    // the lower half is folded over the corners of the square
    let (x, y) = if d.z < 0.0 { (copysign(1.0 - abs(y), x), copysign(1.0 - abs(x), y)) } else { (x, y) };
    ((x * 32767.0 + 32768.5) as u32) | ((y * 32767.0 + 32768.5) as u32) << 16
}
#[inline(always)]
pub fn unpack_dir(p: u32) -> V3 {
    let (x, y) = (((p & 0xffff) as f32 - 32768.0) * (1.0 / 32767.0), ((p >> 16) as f32 - 32768.0) * (1.0 / 32767.0));
    let z = 1.0 - abs(x) - abs(y);
    let t = max(-z, 0.0);
    v3(x - copysign(t, x), y - copysign(t, y), z).normalize()
}
/// Colour from 0 to 1 in 32 bits.
#[inline(always)]
pub fn pack_color(c: V3) -> u32 {
    let q = |x: f32| (saturate(x) * 1023.0 + 0.5) as u32;
    q(c.x) | q(c.y) << 10 | q(c.z) << 20
}
#[inline(always)]
pub fn unpack_color(p: u32) -> V3 {
    let u = |k: u32| (p >> k & 1023) as f32 * (1.0 / 1023.0);
    v3(u(0), u(10), u(20))
}
/// Promise that an address is a multiple of 16: then the GPU reads 16 bytes at once instead of 4.
#[inline(always)]
pub unsafe fn aligned<T>(p: *const T) -> *const T {
    #[cfg(target_arch = "nvptx64")]
    unsafe {
        core::hint::assert_unchecked(p as usize & 15 == 0)
    };
    p
}

/// 3x4 affine transform, row major (what OptiX instances use).
#[repr(C)] #[derive(Clone, Copy, Debug, PartialEq)]
pub struct M34 { pub r: [V4; 3] }
impl Default for M34 { fn default() -> Self { Self::IDENTITY } }
impl M34 {
    pub const IDENTITY: M34 = M34 { r: [v4(1.0, 0.0, 0.0, 0.0), v4(0.0, 1.0, 0.0, 0.0), v4(0.0, 0.0, 1.0, 0.0)] };
    #[inline(always)] pub fn point(&self, p: V3) -> V3 { let h = p.extend(1.0); v3(self.r[0].dot(h), self.r[1].dot(h), self.r[2].dot(h)) }
    #[inline(always)] pub fn vector(&self, d: V3) -> V3 { v3(self.r[0].xyz().dot(d), self.r[1].xyz().dot(d), self.r[2].xyz().dot(d)) }
    /// multiply by the transpose: on the *inverse* matrix this transforms normals
    #[inline(always)] pub fn transpose_vector(&self, d: V3) -> V3 { self.r[0].xyz() * d.x + self.r[1].xyz() * d.y + self.r[2].xyz() * d.z }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approximations_are_close() {
        for i in -100..=100 {
            let x = i as f32 / 100.0;
            assert!((acos(x) - x.acos()).abs() < 6e-4 && (asin(x) - x.asin()).abs() < 6e-4, "{x}");
            for j in -10..10 {
                let y = j as f32 + 0.5;
                assert!((atan2(y, x) - y.atan2(x)).abs() < 6e-4);
            }
        }
        assert!((powf(2.0, 3.5) - 2f32.powf(3.5)).abs() < 1e-3 && (exp(1.0) - 2.7182817).abs() < 1e-5);
    }
    #[test]
    fn packed_directions_stay_close() {
        for k in 0..2000 {
            let z = 1.0 - k as f32 / 999.5;
            let a = k as f32 * 2.399963;
            let r = safe_sqrt(1.0 - z * z);
            let d = v3(r * cos(a), r * sin(a), z);
            assert!((unpack_dir(pack_dir(d)) - d).length() < 1e-4, "{d:?}");
        }
        for d in [v3(0.0, 0.0, 1.0), v3(0.0, 0.0, -1.0), v3(-1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0)] {
            assert!((unpack_dir(pack_dir(d)) - d).length() < 1e-4, "{d:?}");
        }
    }
    #[test]
    fn frames_are_orthonormal() {
        for n in [v3(0.0, 0.0, 1.0), v3(0.0, 0.0, -1.0), v3(0.6, 0.0, 0.8), v3(-0.36, 0.48, -0.8)] {
            let (t, b) = n.frame();
            assert!(t.dot(b).abs() < 1e-5 && t.dot(n).abs() < 1e-5 && (t.cross(b) - n).length() < 1e-5);
        }
    }
}
