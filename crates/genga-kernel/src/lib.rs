//! The render kernel. The same code runs on RTX ray-tracing cores (OptiX), on CUDA and on the CPU, so
//! every device makes the same picture. No allocation, no std, no panics on the GPU side: use
//! `get_unchecked` / raw pointers for indexing in hot code.
//!
//! * [`math`]: vectors and maths that map to GPU instructions
//! * [`trace`]: who finds ray hits; [`accel`] is the software way
//! * [`shade`]: what a surface point looks like to a shader, and what a shader returns
//! * [`svm`]: runs compiled node trees
//! * [`types`]: what the host hands over; [`integrator`] and [`path`]: turn it into pixels, with [`camera`],
//!   [`light`], [`bsdf`], [`subsurface`], [`volume`], [`toon`], [`film`] and [`sampling`]

#![cfg_attr(target_arch = "nvptx64", no_std)]
#![cfg_attr(target_arch = "nvptx64", feature(abi_ptx, asm_experimental_arch, stdarch_nvptx))]
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

pub mod accel;
pub mod bsdf;
pub mod camera;
pub mod develop;
pub mod film;
pub mod ink;
pub mod integrator;
pub mod light;
pub mod math;
pub mod path;
pub mod sampling;
pub mod shade;
pub mod subsurface;
pub mod svm;
pub mod toon;
pub mod trace;
pub mod types;
pub mod volume;

#[cfg(target_arch = "nvptx64")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { core::arch::nvptx::trap() }
}
