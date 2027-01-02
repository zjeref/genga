//! GPU entry points: one ray generation program for OptiX, one kernel for CUDA. Both call
//! `genga_kernel::integrator::pixel_of` for their pixel.

#![cfg_attr(target_arch = "nvptx64", no_std)]
#![cfg_attr(target_arch = "nvptx64", feature(abi_ptx, asm_experimental_arch, stdarch_nvptx))]
#![allow(clippy::missing_safety_doc)]

#[cfg(all(target_arch = "nvptx64", feature = "optix"))]
mod optix;

/// The host looks for this in the PTX text: a kernel built from other sources must not run.
#[unsafe(no_mangle)]
#[used]
pub static GENGA_LAUNCH_SIZE: u32 = size_of::<genga_kernel::accel::Launch>() as u32;

#[cfg(all(target_arch = "nvptx64", feature = "cuda"))]
mod cuda {
    use core::arch::nvptx::*;
    use genga_kernel::{accel::*, integrator};

    #[inline(always)]
    unsafe fn place() -> (u32, u32) {
        unsafe { ((_block_idx_x() * _block_dim_x() + _thread_idx_x()) as u32, (_block_idx_y() * _block_dim_y() + _thread_idx_y()) as u32) }
    }
    #[inline(always)]
    unsafe fn render<const KERNEL: usize>(launch: &Launch) {
        unsafe {
            let (x, y) = place();
            let (x, y) = (launch.x0 + x, launch.y0 + y);
            if x < launch.x1 && y < launch.y1 {
                integrator::pixel_of::<_, KERNEL>(&launch.params, &CompactTracer(launch.params.accel), x, y);
            }
        }
    }
    macro_rules! programs {
        ($($name:ident = $kernel:ident),*) => {$(
            #[unsafe(no_mangle)]
            pub unsafe extern "ptx-kernel" fn $name(launch: Launch) {
                unsafe { render::<{ integrator::$kernel }>(&launch) }
            }
        )*};
    }
    // one per entry of `integrator::KERNELS`
    programs!(path = PATH, skin = SKIN, nearby = NEARBY, fog = FOG, full = FULL, toon = TOON, solid = SOLID, film = FILM);
    #[unsafe(no_mangle)]
    pub unsafe extern "ptx-kernel" fn rays(list: RayList) {
        unsafe { list.run(&CompactTracer(list.accel), place().0) }
    }
}
