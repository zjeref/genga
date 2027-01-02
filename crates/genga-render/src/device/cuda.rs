//! CUDA: the driver library, one shared context, device memory, and the software ray tracer on the
//! GPU for cards or systems without OptiX.

use super::{bvh::*, *};
use genga_kernel::accel::Launch;
#[cfg(test)]
use genga_kernel::{accel::{Ray, RayList}, trace::Hit};
use libloading::Library;
use rayon::prelude::*;
use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char, c_int, c_uint, c_void},
    ptr::null_mut,
    sync::{Arc, Mutex, OnceLock, atomic::{AtomicBool, Ordering}},
    time::Instant,
};

type Ptr = *mut c_void;

macro_rules! api {
    ($($name:ident = $symbol:literal ($($t:ty),*);)*) => {
        /// Functions of the CUDA driver library.
        pub(super) struct Api { $(pub $name: unsafe extern "system" fn($($t),*) -> c_int,)* }
        impl Api {
            fn load(lib: &'static Library) -> std::result::Result<Api, String> {
                Ok(Api { $($name: *unsafe { lib.get(concat!($symbol, "\0").as_bytes()) }.map_err(|_| format!("the NVIDIA driver is too old: {} is missing", $symbol))?,)* })
            }
        }
    };
}
api! {
    init = "cuInit" (c_uint);
    device_count = "cuDeviceGetCount" (*mut c_int);
    device_name = "cuDeviceGetName" (*mut c_char, c_int, c_int);
    device_memory = "cuDeviceTotalMem_v2" (*mut usize, c_int);
    context_create = "cuCtxCreate_v2" (*mut Ptr, c_uint, c_int);
    context_destroy = "cuCtxDestroy_v2" (Ptr);
    context_push = "cuCtxPushCurrent_v2" (Ptr);
    context_pop = "cuCtxPopCurrent_v2" (*mut Ptr);
    stream_create = "cuStreamCreate" (*mut Ptr, c_uint);
    stream_destroy = "cuStreamDestroy_v2" (Ptr);
    stream_wait = "cuStreamSynchronize" (Ptr);
    memory_info = "cuMemGetInfo_v2" (*mut usize, *mut usize);
    alloc = "cuMemAlloc_v2" (*mut u64, usize);
    free = "cuMemFree_v2" (u64);
    to_device = "cuMemcpyHtoD_v2" (u64, *const c_void, usize);
    to_host = "cuMemcpyDtoH_v2" (*mut c_void, u64, usize);
    copy_block = "cuMemcpy2DAsync_v2" (*const BlockCopy, Ptr);
    fill = "cuMemsetD8_v2" (u64, u8, usize);
    module_load = "cuModuleLoadDataEx" (*mut Ptr, *const c_void, c_uint, *const c_int, *const Ptr);
    module_function = "cuModuleGetFunction" (*mut Ptr, Ptr, *const c_char);
    launch = "cuLaunchKernel" (Ptr, c_uint, c_uint, c_uint, c_uint, c_uint, c_uint, c_uint, Ptr, *const *const c_void, Ptr);
}

/// CUDA_MEMCPY2D
#[repr(C)]
pub(super) struct BlockCopy {
    from: End,
    to: End,
    width: usize,
    rows: usize,
}
/// `kind` 2 is device memory
#[repr(C)]
struct End {
    x: usize,
    y: usize,
    kind: c_uint,
    host: Ptr,
    address: u64,
    array: Ptr,
    row: usize,
}

/// The driver library with CUDA started, or why there is none. Loaded once per process.
fn driver() -> std::result::Result<&'static Api, String> {
    static API: OnceLock<std::result::Result<Api, String>> = OnceLock::new();
    API.get_or_init(|| {
        let names: &[&str] = if cfg!(windows) { &["nvcuda.dll"] } else { &["libcuda.so.1", "/usr/lib/wsl/lib/libcuda.so.1", "libcuda.so"] };
        let lib = names.iter().find_map(|n| unsafe { Library::new(n) }.ok()).ok_or("no NVIDIA graphics driver was found on this computer")?;
        let api = Api::load(Box::leak(Box::new(lib)))?;
        match unsafe { (api.init)(0) } {
            0 => {}
            100 => return Err("there is a graphics driver but no NVIDIA graphics card".into()),
            code => return Err(format!("the NVIDIA driver does not start: {}", explain(code))),
        }
        let mut n = 0;
        unsafe { (api.device_count)(&mut n) };
        if n == 0 { Err("there is a graphics driver but no NVIDIA graphics card".into()) } else { Ok(api) }
    })
    .as_ref()
    .map_err(|e| e.clone())
}

/// CUDA error numbers in words.
fn explain(code: c_int) -> String {
    let words = match code {
        2 => "out of memory",
        3 | 4 => "the driver is shutting down",
        100 | 101 => "no such graphics card",
        200 | 218 => "the driver refuses the GPU program",
        201 | 400 | 709 => "the graphics context is gone",
        209 | 300 | 301 => "the GPU program does not fit this card",
        214 => "a memory error in the card",
        700 => "a GPU program read or wrote a wrong address",
        701 => "a GPU program needs too many resources",
        702 => "a GPU program ran too long and was stopped",
        714 | 717 | 718 | 719 => "a GPU program crashed",
        801 => "not supported by this card or driver",
        999 => "unknown driver error",
        _ => "driver error",
    };
    format!("{words} (CUDA {code})")
}
/// After these errors the context and everything in it is dead.
fn fatal(code: c_int) -> bool {
    matches!(code, 201 | 214 | 400 | 700 | 702 | 709 | 714..=720 | 999)
}

/// One CUDA context. All renderers of the process share it: a context costs hundreds of megabytes
/// and a tenth of a second.
pub(super) struct Gpu {
    pub api: &'static Api,
    pub context: Ptr,
    pub name: String,
    total: usize,
    lost: AtomicBool,
    programs: [OnceLock<std::result::Result<usize, String>>; PROGRAMS],
    pub optix: OnceLock<std::result::Result<optix::Rt, String>>,
}
unsafe impl Send for Gpu {}
unsafe impl Sync for Gpu {}

impl Gpu {
    /// The shared context; a new one if the last one died and the driver allows it.
    pub fn get() -> std::result::Result<Arc<Gpu>, String> {
        static GPU: Mutex<Option<Arc<Gpu>>> = Mutex::new(None);
        let mut slot = GPU.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(g) = slot.as_ref().filter(|g| !g.lost()) {
            return Ok(g.clone());
        }
        *slot = None;
        let api = driver()?;
        unsafe {
            let mut name = [0; 256];
            (api.device_name)(name.as_mut_ptr(), 256, 0);
            let name = CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned();
            let mut total = 0;
            (api.device_memory)(&mut total, 0);
            let (mut context, mut old) = (null_mut(), null_mut());
            let code = (api.context_create)(&mut context, 0, 0);
            if fatal(code) {
                // the driver holds a crash against the whole process, whatever it does
                return Err(format!("{name}: {} earlier; restart the program to use the graphics card again", explain(code)));
            }
            if code != 0 {
                return Err(format!("{name}: {}", explain(code)));
            }
            // creating makes it current on this thread; `enter` does that when needed
            (api.context_pop)(&mut old);
            let g = Arc::new(Gpu { api, context, name, total, lost: AtomicBool::new(false), programs: Default::default(), optix: OnceLock::new() });
            *slot = Some(g.clone());
            Ok(g)
        }
    }
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }
    pub fn mark_lost(&self) {
        self.lost.store(true, Ordering::Relaxed);
    }
    /// Make the context current on this thread until the guard is dropped.
    pub fn enter(&self) -> Current {
        unsafe { (self.api.context_push)(self.context) };
        Current(self.api)
    }
    pub fn check(&self, code: c_int, what: &str) -> Result<()> {
        if code == 0 {
            return Ok(());
        }
        if fatal(code) {
            self.mark_lost();
        }
        Err(Error::other(format!("{}: {what} failed: {}", self.name, explain(code))))
    }
    /// (free, total) bytes on the card
    pub fn memory(&self) -> (usize, usize) {
        let (mut free, mut total) = (0, 0);
        let _c = self.enter();
        unsafe { (self.api.memory_info)(&mut free, &mut total) };
        (free, if total == 0 { self.total } else { total })
    }
    pub fn out_of_memory(&self, needed: usize) -> Error {
        let gb = |b: usize| if b < 100 << 20 { format!("{} MB", (b >> 20).max(1)) } else { format!("{:.1} GB", b as f64 / (1u64 << 30) as f64) };
        Error::other(format!("the graphics card is out of memory: needs {}, {} are free; lower the resolution or texture sizes", gb(needed), gb(self.memory().0)))
    }
    /// Address of new memory that lives as long as the context.
    pub fn alloc_raw(&self, size: usize) -> Result<u64> {
        // Windows moves memory out to make room for more than the card has, so a bit too much may work.
        // This can not, but the driver tries for up to 20 seconds.
        if size / 2 > self.total.max(1 << 30) {
            return Err(self.out_of_memory(size));
        }
        let _c = self.enter();
        let mut address = 0;
        match unsafe { (self.api.alloc)(&mut address, size) } {
            2 => Err(self.out_of_memory(size)),
            code => self.check(code, "reserving memory").map(|_| address),
        }
    }
    /// Device memory, not cleared.
    pub fn alloc(self: &Arc<Self>, size: usize) -> Result<Mem> {
        let size = size.max(16);
        Ok(Mem { address: self.alloc_raw(size)?, gpu: self.clone(), size })
    }
    pub fn upload(self: &Arc<Self>, bytes: &[u8]) -> Result<Mem> {
        let m = self.alloc(bytes.len())?;
        m.write(0, bytes)?;
        Ok(m)
    }
    pub fn stream(self: &Arc<Self>) -> Result<Stream> {
        let _c = self.enter();
        let mut handle = null_mut();
        self.check(unsafe { (self.api.stream_create)(&mut handle, 0) }, "creating a stream")?;
        Ok(Stream { gpu: self.clone(), handle })
    }

    /// Kernel number `k`, compiled by the driver on first use (it keeps the result on disk).
    fn kernel(&self, k: usize) -> Result<usize> {
        self.programs[k].get_or_init(|| self.compile(k, &kernel_text("cuda", k)?)).clone().map_err(|e| Error::other(format!("{}: {e}", self.name)))
    }
    fn compile(&self, k: usize, ptx: &str) -> std::result::Result<usize, String> {
        // the driver wants a zero at the end
        let ptx = format!("{ptx}\0");
        let start = std::time::Instant::now();
        unsafe {
            let _c = self.enter();
            let mut log = vec![0u8; 8192];
            let (options, values) = ([5, 6], [log.as_mut_ptr().cast::<c_void>(), log.len() as Ptr]);
            let mut module = null_mut();
            let code = compile_slowly(|| (self.api.module_load)(&mut module, ptx.as_ptr().cast(), 2, options.as_ptr(), values.as_ptr()));
            if code != 0 {
                let log = CStr::from_bytes_until_nul(&log).map(|l| l.to_string_lossy().into_owned()).unwrap_or_default();
                return Err(format!("{} {log}", explain(code)));
            }
            let (mut f, name) = (null_mut(), CString::new(kernel_name(k)).unwrap());
            match (self.api.module_function)(&mut f, module, name.as_ptr()) {
                0 => {
                    log::info!("CUDA kernel \"{}\" ready in {:.0} ms", kernel_name(k), start.elapsed().as_secs_f32() * 1e3);
                    Ok(f as usize)
                }
                code => Err(explain(code)),
            }
        }
    }
}
impl Drop for Gpu {
    fn drop(&mut self) {
        {
            let _c = self.enter();
            self.optix.take();
        }
        unsafe { (self.api.context_destroy)(self.context) };
    }
}

pub(super) struct Current(&'static Api);
impl Drop for Current {
    fn drop(&mut self) {
        let mut old = null_mut();
        unsafe { (self.0.context_pop)(&mut old) };
    }
}

pub(super) struct Stream {
    pub gpu: Arc<Gpu>,
    pub handle: Ptr,
}
unsafe impl Send for Stream {}
impl Stream {
    /// Copy a block of `rows` times `width` bytes. An end is an address and the bytes from row to row.
    pub fn copy_block(&self, from: (u64, usize), to: (u64, usize), width: usize, rows: usize) -> Result<()> {
        let end = |(address, row)| End { x: 0, y: 0, kind: 2, host: null_mut(), address, array: null_mut(), row };
        let block = BlockCopy { from: end(from), to: end(to), width, rows };
        self.gpu.check(unsafe { (self.gpu.api.copy_block)(&block, self.handle) }, "copying on the card")
    }
    pub fn wait(&self, what: &str) -> Result<()> {
        self.gpu.check(unsafe { (self.gpu.api.stream_wait)(self.handle) }, what)
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        let _c = self.gpu.enter();
        unsafe { (self.gpu.api.stream_destroy)(self.handle) };
    }
}

/// A piece of device memory.
pub(super) struct Mem {
    gpu: Arc<Gpu>,
    pub address: u64,
    pub size: usize,
}
impl Mem {
    pub fn write(&self, offset: usize, bytes: &[u8]) -> Result<()> {
        assert!(offset + bytes.len() <= self.size);
        if bytes.is_empty() {
            return Ok(());
        }
        let _c = self.gpu.enter();
        self.gpu.check(unsafe { (self.gpu.api.to_device)(self.address + offset as u64, bytes.as_ptr().cast(), bytes.len()) }, "copying to the card")
    }
    pub fn read(&self, out: &mut [u8]) -> Result<()> {
        assert!(out.len() <= self.size);
        if out.is_empty() {
            return Ok(());
        }
        let _c = self.gpu.enter();
        self.gpu.check(unsafe { (self.gpu.api.to_host)(out.as_mut_ptr().cast(), self.address, out.len()) }, "copying from the card")
    }
    /// New content of any size; the address may change.
    pub fn replace(&mut self, bytes: &[u8]) -> Result<()> {
        if self.size < bytes.len() {
            *self = self.gpu.alloc(bytes.len() + bytes.len() / 4)?;
        }
        self.write(0, bytes)
    }
    pub fn clear(&self) -> Result<()> {
        let _c = self.gpu.enter();
        self.gpu.check(unsafe { (self.gpu.api.fill)(self.address, 0, self.size) }, "clearing memory")
    }
}
impl Drop for Mem {
    fn drop(&mut self) {
        let _c = self.gpu.enter();
        unsafe { (self.gpu.api.free)(self.address) };
    }
}

/// The keyed buffers behind `Backend::upload` and friends.
pub(super) struct Buffers {
    pub gpu: Arc<Gpu>,
    map: HashMap<Key, Mem>,
}
impl Buffers {
    pub fn new(gpu: Arc<Gpu>) -> Buffers {
        Buffers { gpu, map: HashMap::new() }
    }
    fn reserve(&mut self, key: Key, size: usize) -> Result<&Mem> {
        // keep the memory when it fits without wasting much
        if !self.map.get(&key).is_some_and(|m| m.size >= size && m.size <= size * 2 + 65536) {
            self.map.remove(&key);
            self.map.insert(key, self.gpu.alloc(size.next_multiple_of(4096))?);
        }
        Ok(&self.map[&key])
    }
    pub fn upload(&mut self, key: Key, bytes: &[u8]) -> Result<u64> {
        let m = self.reserve(key, bytes.len())?;
        m.write(0, bytes)?;
        Ok(m.address)
    }
    pub fn output(&mut self, key: Key, size: usize) -> Result<u64> {
        let m = self.reserve(key, size)?;
        m.clear()?;
        Ok(m.address)
    }
    pub fn get(&self, key: Key) -> Result<&Mem> {
        self.map.get(&key).ok_or_else(|| Error::other(format!("internal: there is no device buffer {key}")))
    }
    pub fn download(&self, key: Key, out: &mut [u8]) -> Result<()> {
        self.get(key)?.read(out)
    }
    pub fn free(&mut self, key: Key) {
        self.map.remove(&key);
    }
}

/// Cuts big launches into bands: Windows resets a card that is busy for 2 seconds, and the desktop
/// stutters long before that.
#[derive(Default)]
pub(super) struct Pace {
    /// for every `Params::mode`: nanoseconds per sample and pixel, from the top of the picture to the
    /// bottom; 0 = not known. Sky is quick, glass is not.
    cost: HashMap<u32, [f32; ZONES as usize]>,
}
const ZONES: u32 = 32;
impl Pace {
    /// Longest time for one band, in ns.
    const TARGET: f32 = 100e6;

    /// Call `go(launch)` for all rows; it must return when the card is done.
    pub fn run(&mut self, params: &Params, width: u32, height: u32, mut go: impl FnMut(&Launch) -> Result<()>) -> Result<()> {
        if width == 0 {
            return Ok(());
        }
        let row = width as f32 * params.samples.max(1) as f32;
        let cost = self.cost.entry(params.mode).or_insert([0.0; ZONES as usize]);
        let coarse = params.coarse > 1;
        let whole = if coarse { height } else { params.height.max(params.y0 + height) };
        let zone = |y: u32| ((params.y0 * !coarse as u32 + y) as u64 * ZONES as u64 / whole as u64).min(ZONES as u64 - 1) as usize;
        let (mut time, mut launches, mut y) = (0.0, 0, 0);
        while y < height {
            let rows = band(cost, y, height, row, &zone);
            let start = Instant::now();
            go(&Launch { params: *params, x0: 0, y0: y, x1: width, y1: y + rows })?;
            let took = start.elapsed().as_nanos() as f32;
            (time, launches) = (time + took, launches + 1);
            let now = took / (rows as f32 * row);
            for c in &mut cost[zone(y)..=zone(y + rows - 1)] {
                // short launches consist of overhead only: they just show that it is not slower than this
                if took > 300e3 || *c == 0.0 || now < *c {
                    *c = now;
                }
            }
            y += rows;
        }
        log::trace!("{launches} launches, {:.1} ms", time * 1e-6);
        Ok(())
    }
    /// The scene changed and may be much slower to trace now.
    pub fn doubt(&mut self) {
        for (_, cost) in self.cost.iter_mut().filter(|(mode, _)| **mode <= genga_kernel::types::MODE_GUIDES) {
            cost.iter_mut().for_each(|c| *c *= 3.0);
        }
    }
}
/// How many rows from `y` on fit into one band. A row has `row` samples.
fn band(cost: &[f32], y: u32, height: u32, row: f32, zone: &impl Fn(u32) -> usize) -> u32 {
    let worst = cost.iter().fold(0.0, |a: f32, c| a.max(*c));
    if worst == 0.0 {
        // nothing known yet: a few rows tell
        return ((262_144.0 / row) as u32).clamp(1, height - y);
    }
    let (mut time, mut end) = (0.0, y);
    while end < height && time < Pace::TARGET {
        let known = cost[zone(end)];
        time += row * if known > 0.0 { known } else { 2.0 * worst };
        end += 1;
    }
    // close enough to the end: one go
    if height - end < (end - y) / 2 { height - y } else { end - y }
}

/// A mesh tree and its copy on the card.
struct MeshMem {
    /// kept for meshes that move
    tree: Option<MeshTree<Compact>>,
    bounds: Aabb,
    nodes: Mem,
    tris: Mem,
}
pub(crate) struct Cuda {
    buffers: Buffers,
    stream: Stream,
    queue: Queue,
    meshes: HashMap<u64, MeshMem>,
    /// nodes and instances of the scene
    top: [Mem; 2],
    pace: Pace,
    denoiser: Option<denoise::Denoiser>,
    #[cfg(test)]
    other: Option<usize>,
}
impl Cuda {
    pub fn new() -> Result<Cuda> {
        kernel_text("cuda", integrator::FILM).map_err(Error::unsupported)?;
        let gpu = Gpu::get().map_err(Error::unsupported)?;
        Ok(Cuda { stream: gpu.stream()?, top: [gpu.alloc(0)?, gpu.alloc(0)?], buffers: Buffers::new(gpu), queue: Queue::default(), meshes: HashMap::new(), pace: Pace::default(), denoiser: None, #[cfg(test)] other: None })
    }
    /// Copy a tree to the card, over the old one if there is one.
    fn store(&mut self, id: u64, mut tree: MeshTree<Compact>, moves: bool) -> Result<()> {
        let gpu = &self.buffers.gpu;
        let m = match self.meshes.remove(&id) {
            Some(mut m) => {
                m.nodes.replace(bytes(&tree.nodes))?;
                m.tris.replace(bytes(&tree.tris))?;
                (m.bounds, m.tree) = (tree.bounds, None);
                m
            }
            None => MeshMem { nodes: gpu.upload(bytes(&tree.nodes))?, tris: gpu.upload(bytes(&tree.tris))?, bounds: tree.bounds, tree: None },
        };
        (tree.nodes, tree.tris) = (vec![], vec![]);
        self.meshes.insert(id, MeshMem { tree: moves.then_some(tree), ..m });
        Ok(())
    }
    fn build_waiting(&mut self) -> Result<()> {
        let waiting = self.queue.take();
        let jobs: Vec<_> = waiting.iter().map(|(id, w)| (*id, self.old_tree(*id, w.refit), w)).collect();
        let trees: Vec<_> = jobs.into_par_iter().map(|(id, old, w)| (id, MeshTree::update(old, &w.positions, &w.indices), w.refit)).collect();
        let r = trees.into_iter().try_for_each(|(id, t, moves)| self.store(id, t, moves));
        if r.is_err() {
            self.queue.put_back(waiting);
        }
        r
    }
    fn old_tree(&mut self, id: u64, refit: bool) -> Option<MeshTree<Compact>> {
        self.meshes.get_mut(&id)?.tree.take().filter(|_| refit)
    }
}
#[cfg(test)]
impl Cuda {
    /// Trace lists of rays with another kernel from now on, to compare them.
    pub fn use_kernel(&mut self, k: usize) {
        self.other = Some(k);
    }
    pub fn compile(&self, ptx: &str) -> usize {
        self.buffers.gpu.compile(RAYS, ptx).unwrap()
    }
}
impl Backend for Cuda {
    fn kind(&self) -> Device {
        Device::Cuda
    }
    fn name(&self) -> String {
        format!("{} (CUDA)", self.buffers.gpu.name)
    }
    fn lost(&self) -> bool {
        self.buffers.gpu.lost()
    }
    fn upload(&mut self, key: Key, bytes: &[u8]) -> Result<u64> {
        self.buffers.upload(key, bytes)
    }
    fn output(&mut self, key: Key, bytes: usize) -> Result<u64> {
        self.buffers.output(key, bytes)
    }
    fn download(&mut self, key: Key, out: &mut [u8]) -> Result<()> {
        self.buffers.download(key, out)
    }
    fn free(&mut self, key: Key) {
        self.buffers.free(key)
    }
    fn mesh(&mut self, id: u64, positions: &[Vec3], indices: &[[u32; 3]], refit: bool) -> Result<()> {
        let indices = usable_triangles(positions, indices)?;
        if self.queue.add(id, positions, &indices, refit) {
            return if self.queue.is_full() { self.build_waiting() } else { Ok(()) };
        }
        let old = self.old_tree(id, refit);
        self.store(id, MeshTree::update(old, positions, &indices), refit)
    }
    fn free_mesh(&mut self, id: u64) {
        self.queue.remove(id);
        self.meshes.remove(&id);
    }
    fn scene(&mut self, list: &[Instance]) -> Result<Accel> {
        self.build_waiting()?;
        self.pace.doubt();
        let (nodes, instances) = top_tree::<Compact>(list, |id| self.meshes.get(&id).map(|m| Placed { nodes: m.nodes.address, tris: m.tris.address, bounds: m.bounds }));
        self.top[0].replace(bytes(&nodes))?;
        self.top[1].replace(bytes(&instances))?;
        Ok(Accel { nodes: self.top[0].address, instances: self.top[1].address as _, instance_count: instances.len() as u32, ..Accel::EMPTY })
    }
    fn prepare(&mut self, kernel: usize) -> Result<()> {
        self.buffers.gpu.kernel(kernel).map(|_| ())
    }
    fn launch(&mut self, params: &Params, width: u32, height: u32) -> Result<()> {
        let gpu = self.buffers.gpu.clone();
        let _c = gpu.enter();
        let kernel = gpu.kernel(integrator::kernel_of(params))?;
        self.pace.run(params, width, height, |l| {
            const BLOCK: (u32, u32) = (8, 8);
            let args = [(&raw const *l).cast::<c_void>()];
            let (nx, ny) = ((l.x1 - l.x0).div_ceil(BLOCK.0), (l.y1 - l.y0).div_ceil(BLOCK.1));
            gpu.check(unsafe { (gpu.api.launch)(kernel as Ptr, nx, ny, 1, BLOCK.0, BLOCK.1, 1, 0, self.stream.handle, args.as_ptr(), null_mut()) }, "starting the render")?;
            self.stream.wait("rendering")
        })
    }
    /// OptiX does this; it works on the same buffers.
    fn can_double(&mut self, width: u32, height: u32) -> Result<()> {
        let gpu = self.buffers.gpu.clone();
        let _c = gpu.enter();
        let rt = optix::Rt::of(&gpu).map_err(|why| Error::unsupported(format!("the AI denoiser needs OptiX: {why}")))?;
        denoise::load(&mut self.denoiser, denoise::MOST_PIXELS, rt, &self.stream, &self.buffers, (width, height), true, 2)
    }
    fn denoise(&mut self, job: &DenoiseJob) -> Result<bool> {
        let gpu = self.buffers.gpu.clone();
        let _c = gpu.enter();
        let rt = optix::Rt::of(&gpu).map_err(|why| Error::unsupported(format!("the AI denoiser needs OptiX: {why}")))?;
        denoise::denoise(&mut self.denoiser, denoise::MOST_PIXELS, rt, &self.stream, &self.buffers, job).map(|_| true)
    }

    #[cfg(test)]
    fn rays(&mut self, accel: &Accel, rays: &[Ray], any: bool) -> Result<(Vec<Hit>, f32)> {
        let gpu = self.buffers.gpu.clone();
        let _c = gpu.enter();
        let (input, output) = (gpu.upload(bytes(rays))?, gpu.alloc(rays.len() * size_of::<Hit>())?);
        let list = RayList { accel: *accel, rays: input.address as _, hits: output.address as _, count: rays.len() as u32, any: any as u32 };
        let args = [(&raw const list).cast::<c_void>()];
        let start = std::time::Instant::now();
        gpu.check(unsafe { (gpu.api.launch)(self.other.map_or_else(|| gpu.kernel(RAYS), Ok)? as Ptr, list.count.div_ceil(64), 1, 1, 64, 1, 1, 0, self.stream.handle, args.as_ptr(), null_mut()) }, "starting")?;
        self.stream.wait("tracing")?;
        let ms = start.elapsed().as_secs_f32() * 1e3;
        let mut hits = vec![Hit::MISS; rays.len()];
        output.read(bytes_mut(&mut hits))?;
        Ok((hits, ms))
    }
}

/// Name and memory of the card, or why there is none.
pub(super) fn info() -> std::result::Result<(String, usize), String> {
    let api = driver()?;
    let (mut name, mut total) = ([0; 256], 0);
    unsafe {
        (api.device_name)(name.as_mut_ptr(), 256, 0);
        (api.device_memory)(&mut total, 0);
        Ok((CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned(), total))
    }
}
