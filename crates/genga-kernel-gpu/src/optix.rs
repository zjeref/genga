//! OptiX device intrinsics (they are calls the OptiX compiler replaces) and the ray generation
//! program. Hits come back as "hit objects", so there are no closest-hit programs and no payload.

use core::arch::asm;
use genga_kernel::{accel::{Launch, RayList}, integrator, math::V3, trace::*, types::{Params, SEE_CUT}};

// Launch parameters live in constant memory: reading them is cheap and nothing has to be kept in
// registers while rays are traced. The size is generous; the host checks it.
unsafe extern "C" {
    /// in tools/genga_ptx.ll
    fn genga_launch_address() -> *const u8;
}
const _: () = assert!(size_of::<Launch>() <= 2048);

macro_rules! get {
    ($t:ty, $name:literal) => {{
        let r: $t;
        asm!(concat!("call ({r}), ", $name, ", ();"), r = out(reg32) r);
        r
    }};
    ($t:ty, $name:literal, $arg:literal) => {{
        let r: $t;
        asm!(concat!("call ({r}), ", $name, ", ({a});"), r = out(reg32) r, a = in(reg32) $arg);
        r
    }};
}

const DISABLE_ANYHIT: u32 = 1;
const TERMINATE_ON_FIRST_HIT: u32 = 4;
const DISABLE_CLOSESTHIT: u32 = 8;
/// go through the parts of a triangle that are not certain
const ONLY_CERTAIN: u32 = 1 << 10;

#[derive(Clone, Copy)]
struct Rtx {
    scene: u64,
}

impl Rtx {
    #[inline(always)]
    unsafe fn traverse(&self, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32, flags: u32) -> bool {
        unsafe {
            asm!(
                "call ({o0},{o1},{o2},{o3},{o4},{o5},{o6},{o7},{o8},{o9},{o10},{o11},{o12},{o13},{o14},{o15},{o16},{o17},{o18},{o19},{o20},{o21},{o22},{o23},{o24},{o25},{o26},{o27},{o28},{o29},{o30},{o31}), _optix_hitobject_traverse, ({z},{h},{ox},{oy},{oz},{dx},{dy},{dz},{t0},{t1},{tm},{vm},{fl},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z},{z});",
                o0 = out(reg32) _, o1 = out(reg32) _, o2 = out(reg32) _, o3 = out(reg32) _, o4 = out(reg32) _, o5 = out(reg32) _, o6 = out(reg32) _, o7 = out(reg32) _,
                o8 = out(reg32) _, o9 = out(reg32) _, o10 = out(reg32) _, o11 = out(reg32) _, o12 = out(reg32) _, o13 = out(reg32) _, o14 = out(reg32) _, o15 = out(reg32) _,
                o16 = out(reg32) _, o17 = out(reg32) _, o18 = out(reg32) _, o19 = out(reg32) _, o20 = out(reg32) _, o21 = out(reg32) _, o22 = out(reg32) _, o23 = out(reg32) _,
                o24 = out(reg32) _, o25 = out(reg32) _, o26 = out(reg32) _, o27 = out(reg32) _, o28 = out(reg32) _, o29 = out(reg32) _, o30 = out(reg32) _, o31 = out(reg32) _,
                z = in(reg32) 0u32, h = in(reg64) self.scene, ox = in(reg32) o.x, oy = in(reg32) o.y, oz = in(reg32) o.z, dx = in(reg32) d.x, dy = in(reg32) d.y, dz = in(reg32) d.z,
                t0 = in(reg32) tmin, t1 = in(reg32) tmax, tm = in(reg32) 0f32, vm = in(reg32) mask, fl = in(reg32) flags,
            );
            get!(u32, "_optix_hitobject_is_hit") != 0
        }
    }
}

impl Tracer for Rtx {
    #[inline(always)]
    unsafe fn closest(&self, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32) -> Hit {
        unsafe {
            if !self.traverse(o, d, tmin, tmax, mask, DISABLE_ANYHIT | DISABLE_CLOSESTHIT) {
                return Hit::MISS;
            }
            Hit {
                t: get!(f32, "_optix_hitobject_get_ray_tmax"),
                u: get!(f32, "_optix_hitobject_get_attribute", 0u32),
                v: get!(f32, "_optix_hitobject_get_attribute", 1u32),
                prim: get!(u32, "_optix_hitobject_get_primitive_idx"),
                instance: get!(u32, "_optix_hitobject_get_instance_id"),
            }
        }
    }
    #[inline(always)]
    unsafe fn blocked(&self, o: V3, d: V3, tmin: f32, tmax: f32, mask: u32) -> bool {
        unsafe { self.traverse(o, d, tmin, tmax, mask, DISABLE_ANYHIT | DISABLE_CLOSESTHIT | TERMINATE_ON_FIRST_HIT | if mask & SEE_CUT != 0 { ONLY_CERTAIN } else { 0 }) }
    }
    #[inline(always)]
    unsafe fn launched(_: &Params) -> &Params {
        unsafe { &(*(genga_launch_address() as *const Launch)).params }
    }
    #[inline(always)]
    unsafe fn reorder(&self, key: u32, bits: u32) {
        unsafe { asm!("call (), _optix_hitobject_reorder, ({k},{b});", k = in(reg32) key, b = in(reg32) bits) }
    }
}

#[inline(always)]
unsafe fn render<const KERNEL: usize>() {
    unsafe {
        let launch = &*(genga_launch_address() as *const Launch);
        let (x, y) = (get!(u32, "_optix_get_launch_index_x"), get!(u32, "_optix_get_launch_index_y"));
        integrator::pixel_of::<_, KERNEL>(&launch.params, &Rtx { scene: launch.params.accel.handle }, launch.x0 + x, launch.y0 + y);
    }
}
macro_rules! programs {
    ($($name:ident = $kernel:ident),*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "ptx-kernel" fn $name() {
            unsafe { render::<{ integrator::$kernel }>() }
        }
    )*};
}
// one per entry of `integrator::KERNELS`
programs!(__raygen__path = PATH, __raygen__skin = SKIN, __raygen__nearby = NEARBY, __raygen__fog = FOG, __raygen__full = FULL, __raygen__toon = TOON, __raygen__solid = SOLID, __raygen__film = FILM);
#[unsafe(no_mangle)]
pub unsafe extern "ptx-kernel" fn __raygen__rays() {
    unsafe {
        let list = &*(genga_launch_address() as *const RayList);
        list.run(&Rtx { scene: list.accel.handle }, get!(u32, "_optix_get_launch_index_x") + get!(u32, "_optix_get_launch_index_y") * 4096);
    }
}
