//! Devices: memory, ray-tracing structures, running the kernel. The rest of the crate only sees
//! [`Backend`]. (Owner: D1. The trait is the contract with `renderer.rs`, owner K1.)
//!
//! * After changing `genga-kernel` run `tools/build-kernel.sh`: the GPU devices run the PTX files in
//!   `kernels/`. They refuse to start when `Params` has another size than the one in the PTX.
//! * [`usable_transform`] is what instances are placed with; use it for `InstanceData` too, so that
//!   flattened objects shade without NaN.
//! * [`devices`] is the list for `render.devices` (re-export it in `lib.rs`).
//! * When an error leaves the device [`Backend::lost`], open one again and upload everything. After a
//!   crash of a GPU program NVIDIA's driver refuses the card to the whole process, so expect an error
//!   that asks for a restart; `Auto` then gives the CPU.

mod bvh;
mod cpu;
mod cuda;
mod denoise;
mod optix;

use genga_core::*;
use genga_kernel::{accel::Accel, integrator::{self, KERNELS}, math as km, types::Params};
use crate::holes::Holes;
use std::{borrow::Cow, collections::BTreeMap, sync::{Arc, Mutex}};

/// Names a buffer on the device; the caller picks the numbers.
pub(crate) type Key = u64;

pub(crate) trait Backend: Send {
    fn kind(&self) -> Device;
    /// "NVIDIA GeForce RTX 5060 Laptop GPU (OptiX)"
    fn name(&self) -> String;

    /// Copy `bytes` to the device and return the address the kernel uses. A second upload under the
    /// same key replaces the first (the address may change).
    fn upload(&mut self, key: Key, bytes: &[u8]) -> Result<u64>;
    /// Memory the kernel writes to, zeroed.
    fn output(&mut self, key: Key, bytes: usize) -> Result<u64>;
    fn download(&mut self, key: Key, out: &mut [u8]) -> Result<()>;
    fn free(&mut self, key: Key);

    /// Build the ray-tracing structure of one mesh. With `refit`, the triangles are the same as last
    /// time under this id and only positions moved. Small meshes may wait for `scene`, which builds them
    /// all together, so it can also fail for lack of memory.
    fn mesh(&mut self, id: u64, positions: &[Vec3], indices: &[[u32; 3]], refit: bool) -> Result<()>;
    fn free_mesh(&mut self, id: u64);
    /// Can it use what `holes` brings?
    fn takes_holes(&self) -> bool {
        false
    }
    /// Where rays can go through a mesh without asking its material. Takes effect when `mesh` is called next
    /// without `refit`; stays until the mesh is freed.
    fn holes(&mut self, _id: u64, _holes: Option<Arc<Holes>>) {}
    /// Place all instances; `Hit::instance` is the index in this list. Returns what goes into
    /// `Params::accel`.
    fn scene(&mut self, instances: &[Instance]) -> Result<Accel>;

    /// Run the kernel for every pixel of `width` x `height`; returns when done.
    fn launch(&mut self, params: &Params, width: u32, height: u32) -> Result<()>;

    /// The device was reset after a failure and everything on it is gone. Every call fails from now
    /// on; `open` a device again (which may refuse until the program is restarted) and upload anew.
    fn lost(&self) -> bool {
        false
    }

    /// Make a kernel ready (an index of `integrator::KERNELS`), so that the first launch does not wait.
    fn prepare(&mut self, _kernel: usize) -> Result<()> {
        Ok(())
    }

    /// Get ready for a [`DenoiseJob`] with `double` that gets pictures of this size. An error says why not.
    fn can_double(&mut self, _width: u32, _height: u32) -> Result<()> {
        Err(Error::unsupported("only an NVIDIA RTX card with OptiX can double a picture"))
    }
    /// AI denoising on the device. When there is none here, that is an error too, and its text says why:
    /// show it as a warning and use `post::denoise`. (Never `Ok(false)`: nobody would hear of it.)
    fn denoise(&mut self, _job: &DenoiseJob) -> Result<bool> {
        let optix = devices().swap_remove(0);
        Err(Error::unsupported(match optix.reason {
            Some(why) => format!("the AI denoiser needs OptiX: {why}"),
            None => "the AI denoiser runs on the graphics card, but this picture was made on the processor; use the device OPTIX or AUTO".into(),
        }))
    }

    /// Trace a list of rays; returns hits and milliseconds.
    #[cfg(test)]
    fn rays(&mut self, accel: &Accel, rays: &[genga_kernel::accel::Ray], any: bool) -> Result<(Vec<genga_kernel::trace::Hit>, f32)>;
}
pub(crate) struct Instance {
    pub mesh: u64,
    pub object_to_world: Affine3A,
    /// `Visibility` bits 1..16
    pub mask: u8,
}
/// Buffers are keys of earlier `output` calls, `width * height` entries of 4 floats each (flow: 2).
pub(crate) struct DenoiseJob {
    pub width: u32,
    pub height: u32,
    pub color: Key,
    pub albedo: Key,
    /// camera space
    pub normal: Key,
    /// pixels moved since the previous frame, for films
    pub flow: Option<Key>,
    /// reuse the last result (same camera shot, next frame) for stable films
    pub temporal: bool,
    /// may be the same as `color`
    pub output: Key,
    /// 0 = fully denoised .. 1 = untouched
    pub blend: f32,
    /// `output` is twice as wide and high as the rest. Only with `flow`, see [`Backend::can_double`]
    pub double: bool,
}

/// Open the wanted device, or the best one for `Auto`.
pub(crate) fn open(want: Device) -> Result<Box<dyn Backend>> {
    let r: Result<Box<dyn Backend>> = match want {
        Device::Optix => optix::Optix::new().map(|d| Box::new(d) as _),
        Device::Cuda => cuda::Cuda::new().map(|d| Box::new(d) as _),
        Device::Cpu => return Ok(Box::new(cpu::Cpu::default())),
        Device::Auto => return open(Device::Optix).or_else(|_| open(Device::Cuda)).or_else(|_| open(Device::Cpu)),
    };
    if let Err(e) = &r {
        log::info!("{want:?} cannot be used: {e}");
    }
    REFUSED.lock().unwrap_or_else(|e| e.into_inner())[(want == Device::Cuda) as usize] = r.as_ref().err().map(|e| e.to_string());
    r
}
/// Why OptiX and CUDA did not start the last time.
static REFUSED: Mutex<[Option<String>; 2]> = Mutex::new([None, None]);

/// Starts the device in the background. `true`: it is ready, and a picture with this engine begins at
/// once. The first start after an update takes up to a minute, because the graphics driver compiles our
/// GPU code; a program can draw with the CPU until then. An error: this device cannot be used.
pub fn prepare(device: Device, engine: Engine) -> Result<bool> {
    type State = Option<std::result::Result<(), String>>;
    static STATES: Mutex<Vec<((Device, Engine), State)>> = Mutex::new(vec![]);
    if device == Device::Cpu {
        return Ok(true);
    }
    let key = (device, engine);
    let mut states = STATES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, s)) = states.iter().find(|(k, _)| *k == key) {
        return s.clone().map_or(Ok(false), |r| r.map(|_| true).map_err(Error::unsupported));
    }
    states.push((key, None));
    std::thread::spawn(move || {
        let main = match engine {
            Engine::Path | Engine::Fast => integrator::PATH,
            Engine::Toon => integrator::TOON,
            Engine::Solid => integrator::SOLID,
        };
        let mut opened = open(device);
        let r = match &mut opened {
            Ok(d) => [integrator::FILM, main].into_iter().try_for_each(|k| d.prepare(k)).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let mut states = STATES.lock().unwrap_or_else(|e| e.into_inner());
        states.iter_mut().filter(|(k, _)| *k == key).for_each(|s| s.1 = Some(r.clone()));
        drop(states);
        if let (Ok(mut d), integrator::PATH) = (opened, main) {
            // smoke, skin and the like: not needed for the first picture
            _ = [integrator::SKIN, integrator::NEARBY, integrator::FOG].into_iter().try_for_each(|k| d.prepare(k));
        }
    });
    Ok(false)
}

/// One line of `render.devices`.
#[derive(Clone, Debug, serde::Serialize)]
pub struct DeviceInfo {
    pub device: Device,
    /// "NVIDIA GeForce RTX 5060 Laptop GPU"
    pub name: String,
    pub available: bool,
    /// why not, and what to do about it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// bytes on the card; 0 for the CPU
    pub memory: u64,
}
/// Every kind of device, best first: what `Auto` would pick is the first available one. Does not
/// start any of them.
pub fn devices() -> Vec<DeviceInfo> {
    let gpu = cuda::info();
    let (name, memory, why) = match &gpu {
        Ok((n, m)) => (n.clone(), *m as u64, None),
        Err(e) => ("NVIDIA graphics card".into(), 0, Some(e.clone())),
    };
    let [optix, cuda] = REFUSED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let line = |device, reason: Option<String>| DeviceInfo { device, name: name.clone(), available: reason.is_none(), reason, memory };
    vec![
        line(Device::Optix, why.clone().or_else(optix::missing).or(optix)),
        line(Device::Cuda, why.or(cuda)),
        DeviceInfo { device: Device::Cpu, name: format!("CPU ({} threads)", rayon::current_num_threads()), available: true, reason: None, memory: 0 },
    ]
}

pub(crate) fn m34(a: &Affine3A) -> km::M34 {
    let (m, t) = (a.matrix3, a.translation);
    let row = |i: usize| km::v4(m.x_axis[i], m.y_axis[i], m.z_axis[i], t[i]);
    km::M34 { r: [row(0), row(1), row(2)] }
}

/// The GPU code: a file per kernel, in the order of `integrator::KERNELS`, then the one for lists of
/// rays. The driver compiles each when it is first needed and keeps the result on disk.
macro_rules! kernel_files {
    ($kind:literal) => {
        [
            include_str!(concat!("../../kernels/", $kind, "/path.ptx")),
            include_str!(concat!("../../kernels/", $kind, "/skin.ptx")),
            include_str!(concat!("../../kernels/", $kind, "/nearby.ptx")),
            include_str!(concat!("../../kernels/", $kind, "/fog.ptx")),
            include_str!(concat!("../../kernels/", $kind, "/full.ptx")),
            include_str!(concat!("../../kernels/", $kind, "/toon.ptx")),
            include_str!(concat!("../../kernels/", $kind, "/solid.ptx")),
            include_str!(concat!("../../kernels/", $kind, "/film.ptx")),
            include_str!(concat!("../../kernels/", $kind, "/rays.ptx")),
        ]
    };
}
static OPTIX_FILES: [&str; PROGRAMS] = kernel_files!("optix");
static CUDA_FILES: [&str; PROGRAMS] = kernel_files!("cuda");
const PROGRAMS: usize = KERNELS.len() + 1;
#[cfg(test)]
const RAYS: usize = KERNELS.len();

fn kernel_name(k: usize) -> &'static str {
    KERNELS.get(k).copied().unwrap_or("rays")
}
/// The file compiled in, or for tuning `<GENGA_KERNEL_DIR>/<kind>/<kernel>.ptx`.
fn kernel_text(kind: &str, k: usize) -> std::result::Result<Cow<'static, str>, String> {
    let text = match std::env::var_os("GENGA_KERNEL_DIR") {
        Some(d) => {
            let file = std::path::Path::new(&d).join(kind).join(format!("{}.ptx", kernel_name(k)));
            // the one compiled in would be measured in its place
            Cow::Owned(std::fs::read_to_string(&file).map_err(|e| format!("GENGA_KERNEL_DIR is set, but {} cannot be read: {e}", file.display()))?)
        }
        None => Cow::Borrowed(if kind == "optix" { OPTIX_FILES[k] } else { CUDA_FILES[k] }),
    };
    kernel_fits(&text).map(|_| text)
}

/// Compiling the GPU code takes the driver up to a minute the first time; it keeps the result on disk.
/// Says so when it is not done after a moment.
fn compile_slowly<T>(compile: impl FnOnce() -> T) -> T {
    let (done, wait) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        if wait.recv_timeout(std::time::Duration::from_secs(2)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            log::warn!("the graphics driver is preparing the renderer for this card; this takes up to a minute, once after every update");
        }
    });
    let r = compile();
    drop(done);
    r
}

/// Was the PTX compiled from the `Launch` that this program uses?
fn kernel_fits(ptx: &str) -> std::result::Result<(), String> {
    let bytes = ptx.split_once("GENGA_LAUNCH_SIZE[4] = {").and_then(|(_, r)| r.split_once('}')).map(|(b, _)| b).unwrap_or("");
    let size = bytes.split(',').rev().fold(0, |a, b| a * 256 + b.trim().parse::<usize>().unwrap_or(0));
    if size == size_of::<genga_kernel::accel::Launch>() { Ok(()) } else { Err("the compiled GPU kernel does not belong to this version of the program; run tools/build-kernel.sh and build again".into()) }
}

/// What tracers can work with: a matrix that has an inverse. Flat objects (one axis scaled to zero)
/// get a hair of thickness; `None` when nothing is left to see (two axes zero, or not a number).
pub(crate) fn usable_transform(m: &Affine3A) -> Option<Affine3A> {
    if !m.is_finite() {
        return None;
    }
    let c = [m.matrix3.x_axis, m.matrix3.y_axis, m.matrix3.z_axis];
    let size = c.iter().map(|c| c.length()).fold(0.0, f32::max);
    if size < 1e-18 {
        return None;
    }
    // work at size 1 to stay clear of overflow
    let u = c.map(|c| c / size);
    if glam::Mat3A::from_cols_array(&[u[0].x, u[0].y, u[0].z, u[1].x, u[1].y, u[1].z, u[2].x, u[2].y, u[2].z]).determinant().abs() > 1e-7 {
        return Some(*m);
    }
    // the two axes that span the most, and the normal of their plane
    let (a, n) = (0..3).map(|k| (k, u[(k + 1) % 3].cross(u[(k + 2) % 3]))).max_by(|x, y| x.1.length_squared().total_cmp(&y.1.length_squared()))?;
    if n.length_squared() < 1e-14 {
        return None;
    }
    let mut r = *m;
    *[&mut r.matrix3.x_axis, &mut r.matrix3.y_axis, &mut r.matrix3.z_axis][a] += n.normalize() * size * 1e-5;
    Some(r)
}

/// Small meshes wait here until the scene is placed and are then built together, on all cores or in one
/// go on the card: thousands of small objects would take seconds one by one.
#[derive(Default)]
struct Queue {
    list: BTreeMap<u64, Waiting>,
    bytes: usize,
}
struct Waiting {
    positions: Vec<Vec3>,
    indices: Vec<[u32; 3]>,
    refit: bool,
}
impl Queue {
    const SMALL: usize = 1 << 16;
    const FULL: usize = 128 << 20;
    /// Takes the mesh if it is small. With `false` it has to be built now.
    fn add(&mut self, id: u64, positions: &[Vec3], indices: &[[u32; 3]], mut refit: bool) -> bool {
        // what waited under this id is out of date, but if it was a new mesh, this is one too
        refit &= self.remove(id) != Some(false);
        if indices.len() > Self::SMALL {
            return false;
        }
        self.bytes += size_of_val(positions) + size_of_val(indices);
        self.list.insert(id, Waiting { positions: positions.to_vec(), indices: indices.to_vec(), refit });
        true
    }
    fn is_full(&self) -> bool {
        self.bytes > Self::FULL
    }
    /// Was it a refit?
    fn remove(&mut self, id: u64) -> Option<bool> {
        let w = self.list.remove(&id)?;
        self.bytes -= size_of_val(&w.positions[..]) + size_of_val(&w.indices[..]);
        Some(w.refit)
    }
    fn take(&mut self) -> BTreeMap<u64, Waiting> {
        self.bytes = 0;
        std::mem::take(&mut self.list)
    }
    /// They could not be built; the next try gets them again.
    fn put_back(&mut self, list: BTreeMap<u64, Waiting>) {
        self.bytes = list.values().map(|w| size_of_val(&w.positions[..]) + size_of_val(&w.indices[..])).sum();
        self.list = list;
    }
}

/// Indices checked, and triangles with corners that are not numbers made harmless (they keep their
/// place: `Hit::prim` counts all triangles).
fn usable_triangles<'a>(positions: &[Vec3], indices: &'a [[u32; 3]]) -> Result<Cow<'a, [[u32; 3]]>> {
    use rayon::prelude::*;
    let n = positions.len() as u32;
    if let Some(k) = indices.par_iter().with_min_len(8192).position_any(|t| t.iter().any(|i| *i >= n)) {
        return Err(Error::invalid(format!("the mesh is broken: triangle {k} uses vertex {}, but there are only {n} vertices", indices[k].iter().max().unwrap())));
    }
    if positions.par_iter().with_min_len(8192).all(|p| p.is_finite()) {
        return Ok(Cow::Borrowed(indices));
    }
    let Some(good) = positions.iter().position(|p| p.is_finite()) else { return Ok(Cow::Owned(vec![])) };
    Ok(Cow::Owned(indices.iter().map(|t| if t.iter().all(|i| positions[*i as usize].is_finite()) { *t } else { [good as u32; 3] }).collect()))
}

#[cfg(test)]
mod tests;
