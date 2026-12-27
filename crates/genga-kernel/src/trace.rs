//! The contract between the integrator and whatever finds ray hits.

use crate::{math::*, types::Params};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// distance in units of the ray direction; infinity = nothing hit
    pub t: f32,
    /// barycentric weights of triangle corners 1 and 2
    pub u: f32,
    pub v: f32,
    /// triangle index within the mesh
    pub prim: u32,
    /// index into the instance list
    pub instance: u32,
}
impl Hit {
    pub const MISS: Hit = Hit { t: f32::INFINITY, u: 0.0, v: 0.0, prim: !0, instance: !0 };
    #[inline(always)]
    pub fn is_miss(&self) -> bool {
        self.instance == !0
    }
}

/// Finds hits. Implemented by OptiX hardware, by a software tree on CUDA and by one on the CPU.
/// `mask`: only instances whose visibility shares a bit are seen (`genga_core::Visibility` bits:
/// 1 camera, 2 diffuse, 4 glossy, 8 transmission, 16 shadow).
pub trait Tracer: Copy {
    unsafe fn closest(&self, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32) -> Hit;
    /// Is anything in between? Faster than `closest`.
    unsafe fn blocked(&self, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32) -> bool;
    /// Group threads with the same key (material kind) before shading. Only OptiX does something.
    #[inline(always)]
    unsafe fn reorder(&self, _key: u32, _bits: u32) {}
    /// The parameters of the launch, for functions that are called. The address in a register is worth less
    /// than the one the compiler knows.
    #[inline(always)]
    unsafe fn launched(p: &Params) -> &Params {
        p
    }
}
