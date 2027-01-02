//! OptiX: ray-tracing cores and the AI denoiser. The definitions follow OptiX 8.0 (ABI 87), which
//! every driver since 535 understands. The library belongs to the driver; under WSL the driver has
//! only a stub, there `tools/get-optix.py` puts the real one into `~/.local/share/genga/optix`.

use super::{bvh::bytes, cuda::*, *};
use genga_kernel::{accel::Launch, types::{SEE_CUT, SEE_SHADOW_CLEAR}};
#[cfg(test)]
use {super::bvh::bytes_mut, genga_kernel::{accel::{Ray, RayList}, trace::Hit}};
use libloading::Library;
use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char, c_int, c_uint, c_void},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::OnceLock,
};

type Ptr = *mut c_void;
const ABI: c_int = 87;

/// All functions of the library, in the order of its table. The ones we do not use are `Ptr`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Api {
    error_name: Ptr,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    context_create: unsafe extern "C" fn(Ptr, *const ContextOptions, *mut Ptr) -> c_int,
    context_destroy: unsafe extern "C" fn(Ptr) -> c_int,
    context_property: Ptr,
    context_log: Ptr,
    cache_enable: unsafe extern "C" fn(Ptr, c_int) -> c_int,
    cache_location: unsafe extern "C" fn(Ptr, *const c_char) -> c_int,
    unused_a: [Ptr; 4],
    module_create: unsafe extern "C" fn(Ptr, *const ModuleOptions, *const PipelineOptions, *const u8, usize, *mut u8, *mut usize, *mut Ptr) -> c_int,
    unused_b: [Ptr; 2],
    module_destroy: unsafe extern "C" fn(Ptr) -> c_int,
    unused_c: [Ptr; 2],
    group_create: unsafe extern "C" fn(Ptr, *const GroupDesc, c_uint, *const Ptr, *mut u8, *mut usize, *mut Ptr) -> c_int,
    group_destroy: unsafe extern "C" fn(Ptr) -> c_int,
    group_stack: unsafe extern "C" fn(Ptr, *mut [c_uint; 7], Ptr) -> c_int,
    pipeline_create: unsafe extern "C" fn(Ptr, *const PipelineOptions, *const c_uint, *const Ptr, c_uint, *mut u8, *mut usize, *mut Ptr) -> c_int,
    pipeline_destroy: unsafe extern "C" fn(Ptr) -> c_int,
    pipeline_stack: Ptr,
    accel_memory: unsafe extern "C" fn(Ptr, *const AccelOptions, *const BuildInput, c_uint, *mut AccelSizes) -> c_int,
    accel_build: unsafe extern "C" fn(Ptr, Ptr, *const AccelOptions, *const BuildInput, c_uint, u64, usize, u64, usize, *mut u64, *const Emit, c_uint) -> c_int,
    unused_d: [Ptr; 3],
    accel_compact: unsafe extern "C" fn(Ptr, Ptr, u64, u64, usize, *mut u64) -> c_int,
    unused_e: [Ptr; 2],
    maps_memory: unsafe extern "C" fn(Ptr, *const MapsInput, *mut MapsSizes) -> c_int,
    maps_build: unsafe extern "C" fn(Ptr, Ptr, *const MapsInput, *const MapsBuffers) -> c_int,
    unused_f: [Ptr; 4],
    pack_header: unsafe extern "C" fn(Ptr, Ptr) -> c_int,
    launch: unsafe extern "C" fn(Ptr, Ptr, u64, usize, *const BindingTable, c_uint, c_uint, c_uint) -> c_int,
    pub denoiser: denoise::Api,
}
unsafe impl Send for Api {}
unsafe impl Sync for Api {}
const _: () = assert!(size_of::<Api>() == 48 * 8);

#[repr(C)]
struct ContextOptions {
    log: unsafe extern "C" fn(c_uint, *const c_char, *const c_char, Ptr),
    log_data: Ptr,
    log_level: c_int,
    validation: c_int,
}
#[repr(C)]
struct ModuleOptions {
    max_registers: c_int,
    optimization: c_uint,
    debug: c_uint,
    bound_values: *const c_void,
    bound_count: c_uint,
    payload_type_count: c_uint,
    payload_types: *const c_void,
}
#[repr(C)]
struct PipelineOptions {
    motion_blur: c_int,
    graph: c_uint,
    payload_values: c_int,
    attribute_values: c_int,
    exceptions: c_uint,
    params_name: *const c_char,
    primitive_types: c_uint,
    micromaps: c_int,
}
/// Kind, then up to three (module, function name) pairs.
#[repr(C)]
struct GroupDesc {
    kind: c_uint,
    flags: c_uint,
    programs: [(Ptr, *const c_char); 3],
}
const RAYGEN: c_uint = 0x2421;
const MISS: c_uint = 0x2422;
const HITGROUP: c_uint = 0x2424;
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct BindingTable {
    raygen: u64,
    exception: u64,
    miss: u64,
    miss_stride: u32,
    miss_count: u32,
    hit: u64,
    hit_stride: u32,
    hit_count: u32,
    callables: u64,
    callables_stride: u32,
    callables_count: u32,
}
#[repr(C)]
struct AccelOptions {
    flags: c_uint,
    operation: c_uint,
    motion_keys: u16,
    motion_flags: u16,
    motion_time: [f32; 2],
}
const ALLOW_UPDATE: c_uint = 1;
const ALLOW_COMPACTION: c_uint = 2;
const PREFER_FAST_TRACE: c_uint = 4;
const BUILD: c_uint = 0x2161;
const UPDATE: c_uint = 0x2162;
#[repr(C)]
#[derive(Default)]
struct AccelSizes {
    output: usize,
    temp: usize,
    temp_update: usize,
}
#[repr(C)]
struct Emit {
    result: u64,
    kind: c_uint,
}
const COMPACTED_SIZE: c_uint = 0x2181;
#[repr(C)]
#[derive(Clone, Copy)]
struct Triangles {
    vertices: *const u64,
    vertex_count: c_uint,
    vertex_format: c_uint,
    vertex_stride: c_uint,
    indices: u64,
    index_count: c_uint,
    index_format: c_uint,
    index_stride: c_uint,
    pre_transform: u64,
    flags: *const c_uint,
    record_count: c_uint,
    record_offsets: u64,
    record_offset_size: c_uint,
    record_offset_stride: c_uint,
    primitive_offset: c_uint,
    transform_format: c_uint,
    maps: MapsOfTriangles,
}
/// Opacity micromaps: which one each triangle has.
#[repr(C)]
#[derive(Clone, Copy)]
struct MapsOfTriangles {
    /// 0 none, 2 by `index`
    mode: c_uint,
    maps: u64,
    index: u64,
    index_size: c_uint,
    index_stride: c_uint,
    index_offset: c_uint,
    use_count: c_uint,
    uses: *const MapCount,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct MapCount {
    count: c_uint,
    level: c_uint,
    /// 2: four states
    format: c_uint,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct MapPlace {
    offset: u32,
    level: u16,
    format: u16,
}
#[repr(C)]
struct MapsInput {
    flags: c_uint,
    states: u64,
    places: u64,
    place_stride: c_uint,
    count_count: c_uint,
    counts: *const MapCount,
}
#[repr(C)]
#[derive(Default)]
struct MapsSizes {
    output: usize,
    temp: usize,
}
#[repr(C)]
struct MapsBuffers {
    output: u64,
    output_size: usize,
    temp: u64,
    temp_size: usize,
}
/// Opacity micromaps of a mesh on the card.
struct Maps {
    memory: Mem,
    index: Mem,
    uses: Vec<MapCount>,
}
impl Maps {
    const NONE: MapsOfTriangles = MapsOfTriangles { mode: 0, maps: 0, index: 0, index_size: 0, index_stride: 0, index_offset: 0, use_count: 0, uses: null() };
    fn input(&self) -> MapsOfTriangles {
        MapsOfTriangles { mode: 2, maps: self.memory.address, index: self.index.address, index_size: 4, use_count: self.uses.len() as c_uint, uses: self.uses.as_ptr(), ..Self::NONE }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Instances {
    instances: u64,
    count: c_uint,
    stride: c_uint,
}
#[repr(C)]
union Input {
    triangles: Triangles,
    instances: Instances,
    pad: [u64; 128],
}
#[repr(C)]
struct BuildInput {
    kind: c_uint,
    input: Input,
}
const _: () = assert!(size_of::<BuildInput>() == 1032);
#[repr(C)]
#[derive(Clone, Copy)]
struct OptixInstance {
    transform: [f32; 12],
    id: u32,
    record: u32,
    mask: u32,
    flags: u32,
    handle: u64,
    pad: [u32; 2],
}

thread_local! {
    /// what OptiX said last about a problem: error codes alone tell little
    static COMPLAINT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}
unsafe extern "C" fn log_message(level: c_uint, tag: *const c_char, message: *const c_char, _: Ptr) {
    let text = |p: *const c_char| if p.is_null() { "".into() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() };
    if level <= 2 {
        log::warn!("OptiX [{}] {}", text(tag), text(message).trim());
        COMPLAINT.set(text(message).trim().to_string());
    } else {
        log::debug!("OptiX [{}] {}", text(tag), text(message).trim());
    }
}

/// Folders that may hold a real OptiX library, best first.
fn folders() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::env::var_os("GENGA_OPTIX_DIR").map(PathBuf::from).into_iter().collect();
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    if let Some(root) = data.map(|d| d.join("genga/optix")) {
        let mut all: Vec<(Vec<u32>, PathBuf)> = std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| (e.file_name().to_string_lossy().split('.').map(|n| n.parse().unwrap_or(0)).collect(), e.path())).collect();
        all.sort();
        v.extend(all.into_iter().rev().map(|(_, p)| p));
    }
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot").map(PathBuf::from) {
        // the display driver keeps its files in a folder of its own; the newest one is in use
        let store = root.join("System32/DriverStore/FileRepository");
        let mut all: Vec<_> = std::fs::read_dir(store).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join("nvoptix.dll").exists()).collect();
        all.sort_by_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
        v.extend(all);
    }
    v
}
/// The library in `dir`. What it depends on is loaded first by its full path, so that no
/// environment variable is needed.
fn load_from(dir: &Path) -> std::result::Result<Library, String> {
    if cfg!(windows) {
        return unsafe { Library::new(dir.join("nvoptix.dll")) }.map_err(|e| e.to_string());
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().map(|e| e.path()).collect();
    files.sort();
    let find = |stem: &str| files.iter().rev().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(stem)));
    for stem in ["libnvidia-gpucomp.so", "libnvidia-ptxjitcompiler.so", "libnvidia-rtcore.so"] {
        if let Some(p) = find(stem) {
            // stays loaded: OptiX asks for it by name later
            std::mem::forget(unsafe { Library::new(p) }.map_err(|e| e.to_string())?);
        }
    }
    let main = find("libnvoptix.so").ok_or_else(|| format!("no libnvoptix.so in {}", dir.display()))?;
    unsafe { Library::new(main) }.map_err(|e| e.to_string())
}
fn table(lib: Library) -> std::result::Result<Api, String> {
    unsafe {
        let query = *lib.get::<unsafe extern "C" fn(c_int, c_uint, *const c_void, *const c_void, *mut c_void, usize) -> c_int>(b"optixQueryFunctionTable\0").map_err(|_| "it is only a stub")?;
        let mut api = std::mem::MaybeUninit::<Api>::zeroed();
        match query(ABI, 0, null(), null(), api.as_mut_ptr().cast(), size_of::<Api>()) {
            0 => {
                std::mem::forget(lib);
                Ok(api.assume_init())
            }
            7801 => Err("the driver is too old for OptiX 8.0; version 535 or newer is needed".into()),
            code => Err(format!("OptiX error {code}")),
        }
    }
}
/// The OptiX functions, or why there are none. Loaded once per process.
fn library() -> std::result::Result<&'static Api, String> {
    static API: OnceLock<std::result::Result<Api, String>> = OnceLock::new();
    API.get_or_init(|| {
        let mut why = vec![];
        for dir in folders() {
            match load_from(&dir).and_then(table) {
                Ok(api) => return Ok(api),
                Err(e) => why.push(format!("{}: {e}", dir.display())),
            }
        }
        let system = if cfg!(windows) { "nvoptix.dll" } else { "libnvoptix.so.1" };
        match unsafe { Library::new(system) }.map_err(|_| "not there".to_string()).and_then(table) {
            Ok(api) => return Ok(api),
            Err(e) => why.push(format!("{system} of the system: {e}")),
        }
        let hint = if Path::new("/usr/lib/wsl/lib").exists() { "; under WSL run tools/get-optix.py once" } else { "" };
        Err(format!("no OptiX library ({}){hint}", why.join("; ")))
    })
    .as_ref()
    .map_err(|e| e.clone())
}

/// Device context and compiled kernels. One per CUDA context.
pub(super) struct Rt {
    pub api: &'static Api,
    pub context: Ptr,
    programs: [OnceLock<std::result::Result<Program, String>>; PROGRAMS],
}
unsafe impl Send for Rt {}
unsafe impl Sync for Rt {}

/// A kernel with its binding table.
struct Program {
    api: &'static Api,
    pipeline: Ptr,
    /// ray generation, miss, hit
    groups: [Ptr; 3],
    module: Ptr,
    table: BindingTable,
}

impl Rt {
    /// OptiX for this card, started the first time. The context must be current.
    pub fn of(gpu: &Gpu) -> std::result::Result<&Rt, String> {
        library()?;
        gpu.optix.get_or_init(|| Rt::new(gpu)).as_ref().map_err(|e| e.clone())
    }
    /// Turns an error number of the last call into words.
    pub fn check(&self, stream: &Stream, code: c_int, what: &str) -> Result<()> {
        if code == 0 {
            return Ok(());
        }
        // CUDA errors arrive wrapped; asking CUDA tells whether the context survived
        stream.wait(what)?;
        Err(Error::other(format!("{}: {what} failed: {} (OptiX {code}) {}", stream.gpu.name, words(self.api, code), COMPLAINT.take())))
    }
    fn new(gpu: &Gpu) -> std::result::Result<Rt, String> {
        let api = library()?;
        let mut context = null_mut();
        let options = ContextOptions { log: log_message, log_data: null_mut(), log_level: 4, validation: 0 };
        match unsafe { (api.context_create)(gpu.context, &options, &mut context) } {
            0 => Ok(Rt { api, context, programs: Default::default() }),
            code => Err(format!("starting OptiX failed: {} ({code})", words(api, code))),
        }
    }
    /// The kernel number `k`; compiled the first time, which takes seconds when OptiX has not kept the
    /// result of an earlier run on disk.
    fn program(&self, gpu: &Gpu, k: usize) -> Result<&Program> {
        self.programs[k].get_or_init(|| Program::new(self, gpu, k)).as_ref().map_err(|e| Error::other(format!("{}: {e}", gpu.name)))
    }
}
impl Drop for Rt {
    fn drop(&mut self) {
        self.programs = Default::default();
        unsafe { (self.api.context_destroy)(self.context) };
    }
}
fn words(api: &Api, code: c_int) -> String {
    unsafe { CStr::from_ptr((api.error_string)(code)) }.to_string_lossy().into_owned()
}
impl Program {
    fn new(rt: &Rt, gpu: &Gpu, k: usize) -> std::result::Result<Program, String> {
        let ptx = kernel_text("optix", k)?;
        let (api, context) = (rt.api, rt.context);
        let start = std::time::Instant::now();
        let fail = |code: c_int, what: &str, log: &[u8]| {
            let log = CStr::from_bytes_until_nul(log).map(|l| l.to_string_lossy().trim().to_string()).unwrap_or_default();
            if code == 0 { Ok(()) } else { Err(format!("{what} failed: {} ({code}) {log}", words(api, code))) }
        };
        unsafe {
            // leaving early must clean up: `drop` does
            let mut p = Program { api, pipeline: null_mut(), groups: [null_mut(); 3], module: null_mut(), table: BindingTable::default() };
            let options = PipelineOptions {
                motion_blur: 0,
                graph: 2, // instances of meshes, one level
                payload_values: 0,
                attribute_values: 2,
                exceptions: 0,
                params_name: c"genga_launch".as_ptr(),
                primitive_types: 1 << 31, // triangles
                micromaps: 1,
            };
            // level 3, not "default": the same speed, compiled in two thirds of the time. All registers there
            // are: left alone it takes 128 and keeps the rest in memory, a third slower (0 = left alone)
            let module_options = ModuleOptions { max_registers: 255, optimization: 0x2343, debug: 0x2350, bound_values: null(), bound_count: 0, payload_type_count: 0, payload_types: null() };
            let mut log = vec![0u8; 8192];
            let mut n = log.len();
            let code = compile_slowly(|| (api.module_create)(context, &module_options, &options, ptx.as_ptr(), ptx.len(), log.as_mut_ptr(), &mut n, &mut p.module));
            fail(code, "compiling the kernel", &log)?;
            let none = (null_mut(), null());
            let entry = CString::new(format!("__raygen__{}", kernel_name(k))).unwrap();
            let desc = [
                GroupDesc { kind: RAYGEN, flags: 0, programs: [(p.module, entry.as_ptr()), none, none] },
                GroupDesc { kind: MISS, flags: 0, programs: [none; 3] },
                GroupDesc { kind: HITGROUP, flags: 0, programs: [none; 3] },
            ];
            n = log.len();
            let group_options = [null_mut(); 1];
            fail((api.group_create)(context, desc.as_ptr(), 3, group_options.as_ptr(), log.as_mut_ptr(), &mut n, p.groups.as_mut_ptr()), "creating program groups", &log)?;
            n = log.len();
            let depth = 1;
            fail((api.pipeline_create)(context, &options, &depth, p.groups.as_ptr(), 3, log.as_mut_ptr(), &mut n, &mut p.pipeline), "linking the kernel", &log)?;
            let mut records = [[0u8; 48]; 3];
            for (r, g) in records.iter_mut().zip(p.groups) {
                fail((api.pack_header)(g, r.as_mut_ptr().cast()), "filling the binding table", &[])?;
            }
            let at = gpu.alloc_raw(size_of_val(&records)).map_err(|e| e.to_string())?;
            (gpu.api.to_device)(at, records.as_ptr().cast(), size_of_val(&records));
            p.table = BindingTable { raygen: at, miss: at + 48, miss_stride: 48, miss_count: 1, hit: at + 96, hit_stride: 48, hit_count: 1, ..Default::default() };
            // what has to be saved around every ray: less is faster
            let mut stack = [0; 7];
            (api.group_stack)(p.groups[0], &mut stack, p.pipeline);
            log::info!("OptiX kernel \"{}\" ready in {:.0} ms, {} bytes of state per ray", kernel_name(k), start.elapsed().as_secs_f32() * 1e3, stack[0]);
            Ok(p)
        }
    }
}
impl Drop for Program {
    fn drop(&mut self) {
        unsafe {
            if !self.pipeline.is_null() {
                (self.api.pipeline_destroy)(self.pipeline);
            }
            for g in self.groups.into_iter().filter(|g| !g.is_null()) {
                (self.api.group_destroy)(g);
            }
            if !self.module.is_null() {
                (self.api.module_destroy)(self.module);
            }
        }
    }
}

/// The structure of one mesh.
struct Blas {
    /// 0: a mesh without triangles
    handle: u64,
    memory: Mem,
    /// for meshes that move, the numbers that must stay the same: triangles and vertices
    moving: Option<(usize, usize)>,
    /// how often it was adjusted since it was built
    steps: u32,
    maps: Option<Maps>,
}
/// After this many adjustments a moving mesh is built anew; the structure gets slower each time.
const STEPS: u32 = 12;
/// One mesh to build or adjust.
struct Job<'a> {
    id: u64,
    positions: Cow<'a, [Vec3]>,
    indices: Cow<'a, [[u32; 3]]>,
    moves: bool,
}
pub(crate) struct Optix {
    buffers: Buffers,
    stream: Stream,
    queue: Queue,
    meshes: HashMap<u64, Blas>,
    holes: HashMap<u64, Arc<Holes>>,
    top: Vec<Mem>,
    params: Mem,
    pace: Pace,
    denoiser: Option<denoise::Denoiser>,
    pub most_denoised_at_once: u32,
}
impl Optix {
    pub fn new() -> Result<Optix> {
        kernel_text("optix", integrator::FILM).map_err(Error::unsupported)?;
        let gpu = Gpu::get().map_err(Error::unsupported)?;
        {
            let _c = gpu.enter();
            Rt::of(&gpu).map_err(Error::unsupported)?;
        }
        Ok(Optix { stream: gpu.stream()?, params: gpu.alloc(size_of::<Launch>())?, buffers: Buffers::new(gpu), queue: Queue::default(), meshes: HashMap::new(), holes: HashMap::new(), top: vec![], pace: Pace::default(), denoiser: None, most_denoised_at_once: denoise::MOST_PIXELS })
    }
    fn rt(&self) -> &Rt {
        self.buffers.gpu.optix.get().unwrap().as_ref().ok().unwrap()
    }
    fn check(&self, code: c_int, what: &str) -> Result<()> {
        self.rt().check(&self.stream, code, what)
    }
    /// Bring the holes of a mesh to the card.
    fn maps(&self, holes: &Holes) -> Result<Maps> {
        let gpu = &self.buffers.gpu;
        let (mut states, mut places) = (vec![], vec![]);
        for m in &holes.maps {
            states.resize(states.len().next_multiple_of(m.states.len().min(128)), 0);
            places.push(MapPlace { offset: states.len() as u32, level: m.level as u16, format: 2 });
            states.extend_from_slice(&m.states);
        }
        let count = |of: &mut dyn Iterator<Item = u32>| {
            let mut n = [0; 13];
            of.for_each(|l| n[l as usize] += 1);
            (0..13).filter(|l| n[*l] > 0).map(|l| MapCount { count: n[l], level: l as c_uint, format: 2 }).collect::<Vec<_>>()
        };
        let counts = count(&mut holes.maps.iter().map(|m| m.level));
        let uses = count(&mut holes.index.iter().filter(|i| **i >= 0).map(|i| holes.maps[*i as usize].level));
        let (states, places) = (gpu.upload(&states)?, gpu.upload(bytes(&places))?);
        let input = MapsInput { flags: 1, states: states.address, places: places.address, place_stride: 0, count_count: counts.len() as c_uint, counts: counts.as_ptr() };
        let (rt, mut size) = (self.rt(), MapsSizes::default());
        self.check(unsafe { (rt.api.maps_memory)(rt.context, &input, &mut size) }, "measuring the holes of a mesh")?;
        let (memory, temp) = (gpu.alloc(size.output)?, gpu.alloc(size.temp)?);
        let to = MapsBuffers { output: memory.address, output_size: size.output, temp: temp.address, temp_size: size.temp };
        self.check(unsafe { (rt.api.maps_build)(rt.context, self.stream.handle, &input, &to) }, "building the holes of a mesh")?;
        self.stream.wait("building the holes of a mesh")?;
        Ok(Maps { memory, index: gpu.upload(bytes(&holes.index))?, uses })
    }
    /// Build or adjust the structures of some meshes in one go. Meshes that hold still are compacted
    /// (to about half the memory), the others stay ready to be adjusted.
    fn build(&mut self, jobs: &[Job]) -> Result<()> {
        let gpu = self.buffers.gpu.clone();
        let _c = gpu.enter();
        let place = |at: &mut usize, size: usize, align: usize| {
            let a = at.next_multiple_of(align);
            *at = a + size;
            a as u64
        };
        // all input in one piece
        let mut size = 0;
        let at: Vec<(u64, u64)> = jobs.iter().map(|j| (place(&mut size, size_of_val(&*j.positions), 4), place(&mut size, size_of_val(&*j.indices), 4))).collect();
        let mut data = Vec::with_capacity(size);
        jobs.iter().for_each(|j| {
            data.extend_from_slice(bytemuck::cast_slice(&j.positions));
            data.extend_from_slice(bytemuck::cast_slice(&j.indices));
        });
        let data = gpu.upload(&data)?;
        let vertices: Vec<u64> = at.iter().map(|(v, _)| data.address + v).collect();
        let geometry_flags = 1; // no any-hit programs

        struct Plan {
            old: Option<Blas>,
            maps: Option<Maps>,
            options: AccelOptions,
            input: BuildInput,
            sizes: AccelSizes,
            out: u64,
            temp: u64,
        }
        let rt_api = self.rt().api;
        let context = self.rt().context;
        let mut plans = vec![];
        let (mut out_size, mut temp_size) = (0, jobs.len() * 8);
        for (k, j) in jobs.iter().enumerate() {
            let old = self.meshes.remove(&j.id).filter(|b| j.moves && b.moving == Some((j.indices.len(), j.positions.len())) && b.steps < STEPS + (j.id % 8) as u32);
            let maps = match self.holes.get(&j.id).filter(|h| old.is_none() && h.index.len() == j.indices.len()) {
                Some(h) => Some(self.maps(h)?),
                None => None,
            };
            let mut input = BuildInput { kind: 0x2141, input: Input { pad: [0; 128] } };
            input.input.triangles = Triangles {
                vertices: &vertices[k],
                vertex_count: j.positions.len() as c_uint,
                vertex_format: 0x2121,
                vertex_stride: 12,
                indices: data.address + at[k].1,
                index_count: j.indices.len() as c_uint,
                index_format: 0x2103,
                index_stride: 12,
                pre_transform: 0,
                flags: &geometry_flags,
                record_count: 1,
                record_offsets: 0,
                record_offset_size: 0,
                record_offset_stride: 0,
                primitive_offset: 0,
                transform_format: 0,
                maps: maps.as_ref().or(old.as_ref().and_then(|b| b.maps.as_ref())).map_or(Maps::NONE, |m| m.input()),
            };
            let options = AccelOptions { flags: PREFER_FAST_TRACE | if j.moves { ALLOW_UPDATE } else { ALLOW_COMPACTION }, operation: if old.is_some() { UPDATE } else { BUILD }, motion_keys: 0, motion_flags: 0, motion_time: [0.0; 2] };
            let mut sizes = AccelSizes::default();
            if !j.indices.is_empty() {
                self.check(unsafe { (rt_api.accel_memory)(context, &options, &input, 1, &mut sizes) }, "measuring a ray-tracing structure")?;
            }
            let out = if j.moves { 0 } else { place(&mut out_size, sizes.output, 128) };
            let temp = place(&mut temp_size, if old.is_some() { sizes.temp_update } else { sizes.temp }, 128);
            plans.push(Plan { old, maps, options, input, sizes, out, temp });
        }
        let (out, temp) = (gpu.alloc(out_size)?, gpu.alloc(temp_size)?);
        let mut made = vec![];
        for (k, (p, j)) in plans.into_iter().zip(jobs).enumerate() {
            let moving = j.moves.then_some((j.indices.len(), j.positions.len()));
            if j.indices.is_empty() {
                made.push(Blas { handle: 0, memory: gpu.alloc(0)?, moving: None, steps: 0, maps: None });
                continue;
            }
            let updated = p.old.is_some();
            let mut b = match p.old {
                Some(b) => Blas { steps: b.steps + 1, ..b },
                None => Blas { handle: 0, memory: gpu.alloc(if j.moves { p.sizes.output } else { 0 })?, moving, steps: 0, maps: p.maps },
            };
            let to = if j.moves { b.memory.address } else { out.address + p.out };
            let emit = Emit { result: temp.address + 8 * k as u64, kind: COMPACTED_SIZE };
            let temp_size = if updated { p.sizes.temp_update } else { p.sizes.temp };
            let code = unsafe {
                (rt_api.accel_build)(context, self.stream.handle, &p.options, &p.input, 1, temp.address + p.temp, temp_size, to, p.sizes.output, &mut b.handle, if j.moves { null() } else { &emit }, !j.moves as c_uint)
            };
            self.check(code, "building a ray-tracing structure")?;
            made.push(b);
        }
        self.stream.wait("building ray-tracing structures")?;
        if jobs.iter().any(|j| !j.moves) {
            let mut sizes = vec![0u64; jobs.len()];
            temp.read(bytemuck::cast_slice_mut(&mut sizes))?;
            drop(temp);
            for ((b, j), size) in made.iter_mut().zip(jobs).zip(sizes) {
                if !j.moves && !j.indices.is_empty() {
                    b.memory = gpu.alloc(size as usize)?;
                    self.check(unsafe { (rt_api.accel_compact)(context, self.stream.handle, b.handle, b.memory.address, size as usize, &mut b.handle) }, "compacting a ray-tracing structure")?;
                }
            }
            self.stream.wait("compacting ray-tracing structures")?;
        }
        self.meshes.extend(jobs.iter().map(|j| j.id).zip(made));
        Ok(())
    }
    fn build_waiting(&mut self) -> Result<()> {
        let waiting = self.queue.take();
        let jobs: Vec<Job> = waiting.iter().map(|(id, w)| Job { id: *id, positions: (&w.positions).into(), indices: (&w.indices).into(), moves: w.refit }).collect();
        // not too many at once: both sizes of still meshes need room at the same time
        let r = jobs.chunks(1024).try_for_each(|j| self.build(j));
        if r.is_err() {
            self.queue.put_back(waiting);
        }
        r
    }
}
impl Backend for Optix {
    fn kind(&self) -> Device {
        Device::Optix
    }
    fn name(&self) -> String {
        format!("{} (OptiX)", self.buffers.gpu.name)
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
        // repaired triangles may be others than last time
        let refit = refit && matches!(indices, Cow::Borrowed(_));
        if self.queue.add(id, positions, &indices, refit) {
            return if self.queue.is_full() { self.build_waiting() } else { Ok(()) };
        }
        self.build(&[Job { id, positions: positions.into(), indices, moves: refit }])
    }
    fn free_mesh(&mut self, id: u64) {
        self.queue.remove(id);
        self.meshes.remove(&id);
        self.holes.remove(&id);
    }
    fn takes_holes(&self) -> bool {
        true
    }
    fn holes(&mut self, id: u64, holes: Option<Arc<Holes>>) {
        match holes {
            Some(h) => self.holes.insert(id, h),
            None => self.holes.remove(&id),
        };
    }
    fn scene(&mut self, list: &[Instance]) -> Result<Accel> {
        self.build_waiting()?;
        self.pace.doubt();
        let placed: Vec<OptixInstance> = list
            .iter()
            .enumerate()
            .filter_map(|(k, i)| {
                let Blas { handle, maps, .. } = self.meshes.get(&i.mesh)?;
                let (handle, mask) = (*handle, i.mask as u32 | if maps.is_some() && i.mask as u32 & SEE_SHADOW_CLEAR != 0 { SEE_CUT } else { 0 });
                let m = m34(&usable_transform(&i.object_to_world)?);
                let transform = std::array::from_fn(|k| [m.r[k / 4].x, m.r[k / 4].y, m.r[k / 4].z, m.r[k / 4].w][k % 4]);
                (handle != 0 && i.mask != 0).then_some(OptixInstance { transform, id: k as u32, record: 0, mask, flags: 0, handle, pad: [0; 2] })
            })
            .collect();
        self.top.clear();
        if placed.is_empty() {
            return Ok(Accel::EMPTY);
        }
        let gpu = self.buffers.gpu.clone();
        let _c = gpu.enter();
        let instances = gpu.upload(bytes(&placed))?;
        let mut input = BuildInput { kind: 0x2143, input: Input { pad: [0; 128] } };
        input.input.instances = Instances { instances: instances.address, count: placed.len() as c_uint, stride: 0 };
        let options = AccelOptions { flags: PREFER_FAST_TRACE, operation: BUILD, motion_keys: 0, motion_flags: 0, motion_time: [0.0; 2] };
        let (rt, mut s, mut handle) = (self.rt(), AccelSizes::default(), 0);
        self.check(unsafe { (rt.api.accel_memory)(rt.context, &options, &input, 1, &mut s) }, "measuring the scene's structure")?;
        let (out, temp) = (gpu.alloc(s.output)?, gpu.alloc(s.temp)?);
        self.check(unsafe { (rt.api.accel_build)(rt.context, self.stream.handle, &options, &input, 1, temp.address, s.temp, out.address, s.output, &mut handle, null(), 0) }, "building the scene's structure")?;
        self.stream.wait("building the scene's structure")?;
        self.top = vec![out];
        Ok(Accel { handle, instance_count: list.len() as u32, ..Accel::EMPTY })
    }
    fn launch(&mut self, params: &Params, width: u32, height: u32) -> Result<()> {
        let gpu = self.buffers.gpu.clone();
        let _c = gpu.enter();
        let mut pace = std::mem::take(&mut self.pace);
        let program = self.rt().program(&gpu, integrator::kernel_of(params));
        let r = program.and_then(|program| pace.run(params, width, height, |l| {
            self.params.write(0, bytes(std::slice::from_ref(l)))?;
            let code = unsafe { (program.api.launch)(program.pipeline, self.stream.handle, self.params.address, size_of::<Launch>(), &program.table, l.x1 - l.x0, l.y1 - l.y0, 1) };
            self.check(code, "rendering")?;
            self.stream.wait("rendering")
        }));
        self.pace = pace;
        r
    }
    fn prepare(&mut self, kernel: usize) -> Result<()> {
        let _c = self.buffers.gpu.enter();
        self.rt().program(&self.buffers.gpu, kernel).map(|_| ())
    }
    fn can_double(&mut self, width: u32, height: u32) -> Result<()> {
        let gpu = self.buffers.gpu.clone();
        let _c = gpu.enter();
        let mut keep = self.denoiser.take();
        let r = denoise::load(&mut keep, self.most_denoised_at_once, self.rt(), &self.stream, &self.buffers, (width, height), true, 2);
        self.denoiser = keep;
        r
    }
    fn denoise(&mut self, job: &DenoiseJob) -> Result<bool> {
        let gpu = self.buffers.gpu.clone();
        let _c = gpu.enter();
        let mut keep = self.denoiser.take();
        let r = denoise::denoise(&mut keep, self.most_denoised_at_once, self.rt(), &self.stream, &self.buffers, job);
        self.denoiser = keep;
        r.map(|_| true)
    }

    #[cfg(test)]
    fn rays(&mut self, accel: &Accel, rays: &[Ray], any: bool) -> Result<(Vec<Hit>, f32)> {
        let gpu = self.buffers.gpu.clone();
        let _c = gpu.enter();
        let (input, output) = (gpu.upload(bytes(rays))?, gpu.alloc(rays.len() * size_of::<Hit>())?);
        let list = RayList { accel: *accel, rays: input.address as _, hits: output.address as _, count: rays.len() as u32, any: any as u32 };
        self.params.write(0, bytes(&[list]))?;
        let program = self.rt().program(&gpu, RAYS)?;
        let start = std::time::Instant::now();
        let code = unsafe { (program.api.launch)(program.pipeline, self.stream.handle, self.params.address, size_of::<RayList>(), &program.table, 4096, list.count.div_ceil(4096), 1) };
        self.check(code, "tracing")?;
        self.stream.wait("tracing")?;
        let ms = start.elapsed().as_secs_f32() * 1e3;
        let mut hits = vec![Hit::MISS; rays.len()];
        output.read(bytes_mut(&mut hits))?;
        Ok((hits, ms))
    }
}

/// Nothing if OptiX can be used, else the reason.
pub(super) fn missing() -> Option<String> {
    library().err()
}
