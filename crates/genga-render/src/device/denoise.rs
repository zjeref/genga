//! The AI denoiser of OptiX. One picture at a time or, for films, each one with the help of the last
//! result, moved along the motion vectors.

use super::{cuda::*, optix::Rt, *};
use std::{ffi::{c_int, c_uint, c_void}, ptr::null_mut, sync::Arc};

type Ptr = *mut c_void;

/// The part of the function table that belongs to the denoiser.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Api {
    create: unsafe extern "C" fn(Ptr, c_uint, *const Options, *mut Ptr) -> c_int,
    destroy: unsafe extern "C" fn(Ptr) -> c_int,
    memory: unsafe extern "C" fn(Ptr, c_uint, c_uint, *mut Sizes) -> c_int,
    setup: unsafe extern "C" fn(Ptr, Ptr, c_uint, c_uint, u64, usize, u64, usize) -> c_int,
    invoke: unsafe extern "C" fn(Ptr, Ptr, *const Settings, u64, usize, *const Guides, *const Layer, c_uint, c_uint, c_uint, u64, usize) -> c_int,
    intensity: Ptr,
    average: unsafe extern "C" fn(Ptr, Ptr, *const Image, u64, u64, usize) -> c_int,
    custom: Ptr,
}
#[repr(C)]
struct Options {
    albedo: c_uint,
    normal: c_uint,
    alpha: c_uint,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Sizes {
    state: usize,
    scratch_with_overlap: usize,
    scratch: usize,
    overlap: c_uint,
    average: usize,
    intensity: usize,
    /// bytes per pixel of the network's own memory of the last frame
    inner: usize,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Image {
    data: u64,
    width: c_uint,
    height: c_uint,
    row: c_uint,
    pixel: c_uint,
    format: c_uint,
}
const FLOAT2: c_uint = 0x2208;
const FLOAT4: c_uint = 0x2204;
const INNER: c_uint = 0x2209;
#[repr(C)]
#[derive(Default)]
struct Guides {
    albedo: Image,
    normal: Image,
    flow: Image,
    previous_inner: Image,
    inner: Image,
    trust: Image,
}
#[repr(C)]
#[derive(Default)]
struct Layer {
    input: Image,
    previous: Image,
    output: Image,
    kind: c_uint,
}
#[repr(C)]
struct Settings {
    intensity: u64,
    blend: f32,
    average: u64,
    use_previous: c_uint,
}
const AOV: c_uint = 0x2324;
const TEMPORAL_AOV: c_uint = 0x2326;
/// makes the picture twice as wide and high while it cleans it. Everything that goes in has the small size;
/// the result, the last result and the network's own memory have the big one
const TEMPORAL_DOUBLE: c_uint = 0x2328;

/// The network, set up for one size of picture, and what it remembers of the last frame.
pub(super) struct Denoiser {
    gpu: Arc<Gpu>,
    api: Api,
    handle: Ptr,
    temporal: bool,
    /// how much wider and higher the result is: 1 or 2
    times: u32,
    /// of what goes in
    size: (u32, u32),
    /// whole blocks
    grid: (u32, u32),
    /// what the network sees at once
    tile: (u32, u32),
    overlap: u32,
    state: Mem,
    scratch: Mem,
    /// average colour of the picture: tiles must agree on the exposure
    average: Mem,
    /// copies of colour, albedo, normal and flow in the size of the grid; empty when the picture fits
    filled: Vec<Mem>,
    /// result and inner state of the last frame and of this one
    history: Vec<[Mem; 2]>,
    inner: usize,
    /// `history[0]` holds the last frame
    remembers: bool,
}
unsafe impl Send for Denoiser {}
impl Drop for Denoiser {
    fn drop(&mut self) {
        let _c = self.gpu.enter();
        unsafe { (self.api.destroy)(self.handle) };
    }
}

/// Bigger pictures are cut: one launch should not block the card for long.
pub(super) const MOST_PIXELS: u32 = 4096 * 2304;
/// The network works on blocks of this size and fills up what is missing with black, which spoils the
/// last rows of the picture. So it only gets whole blocks: the picture is continued by its mirror image.
const BLOCK: u32 = 64;

/// One tile along one axis: it starts to read at `from` and writes the part from `start` to `end`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    from: u32,
    start: u32,
    end: u32,
}
/// All tiles read `tile` pixels; the last one ends with the picture.
fn spans(size: u32, tile: u32, overlap: u32) -> Vec<Span> {
    let overlap = overlap.min(tile / 4);
    let (mut list, mut start) = (vec![], 0);
    while start < size {
        let from = (start - overlap.min(start)).min(size - tile);
        let end = if from + tile == size { size } else { from + tile - overlap };
        list.push(Span { from, start, end });
        start = end;
    }
    list
}

impl Denoiser {
    /// The context must be current.
    fn new(rt: &Rt, gpu: &Arc<Gpu>, stream: &Stream, size: (u32, u32), temporal: bool, times: u32, most: u32) -> Result<Denoiser> {
        let api = rt.api.denoiser;
        let options = Options { albedo: 1, normal: 1, alpha: 1 };
        let mut handle = null_mut();
        let kind = match (temporal, times) { (_, 2) => TEMPORAL_DOUBLE, (true, _) => TEMPORAL_AOV, _ => AOV };
        rt.check(stream, unsafe { (api.create)(rt.context, kind, &options, &mut handle) }, "loading the denoiser")?;
        let grid = (size.0.next_multiple_of(BLOCK), size.1.next_multiple_of(BLOCK));
        let nothing = || gpu.alloc(0);
        let mut d = Denoiser { gpu: gpu.clone(), api, handle, temporal, times, size, grid, tile: grid, overlap: 0, state: nothing()?, scratch: nothing()?, average: gpu.alloc(12)?, filled: vec![], history: vec![], inner: 0, remembers: false };
        while d.tile.0 * d.tile.1 > most && d.halve() {}
        loop {
            match d.set_up(rt, stream) {
                // short of memory: smaller pieces
                Err(e) if !gpu.lost() && d.halve() => log::info!("denoising in smaller tiles: {e}"),
                r => return r.map(|_| d),
            }
        }
    }
    /// Smaller tiles; `false` when they are small already.
    fn halve(&mut self) -> bool {
        let longer = if self.tile.0 > self.tile.1 { &mut self.tile.0 } else { &mut self.tile.1 };
        if *longer <= 512 {
            return false;
        }
        *longer = (*longer / 2).next_multiple_of(BLOCK);
        true
    }
    fn set_up(&mut self, rt: &Rt, stream: &Stream) -> Result<()> {
        let (w, h) = self.tile;
        let mut s = Sizes::default();
        // give back before taking more
        self.history.clear();
        self.filled.clear();
        (self.state, self.scratch) = (self.gpu.alloc(0)?, self.gpu.alloc(0)?);
        rt.check(stream, unsafe { (self.api.memory)(self.handle, w, h, &mut s) }, "measuring the denoiser")?;
        (self.overlap, self.inner) = (s.overlap.next_multiple_of(BLOCK), s.inner);
        (self.state, self.scratch) = (self.gpu.alloc(s.state)?, self.gpu.alloc(s.scratch.max(s.average))?);
        let n = self.grid.0 as usize * self.grid.1 as usize;
        if self.grid != self.size {
            for pixel in [16, 16, 16, 8].iter().take(3 + self.temporal as usize) {
                self.filled.push(self.gpu.alloc(n * pixel)?);
            }
        }
        if self.temporal {
            let n = n * (self.times * self.times) as usize;
            self.history = vec![[self.gpu.alloc(n * 16)?, self.gpu.alloc(n * s.inner)?], [self.gpu.alloc(n * 16)?, self.gpu.alloc(n * s.inner)?]];
        }
        rt.check(stream, unsafe { (self.api.setup)(self.handle, stream.handle, w, h, self.state.address, self.state.size, self.scratch.address, self.scratch.size) }, "setting up the denoiser")
    }
    /// Copy a picture into the grid and continue it at the right and at the bottom.
    fn fill(&self, stream: &Stream, picture: &Image, own: &Mem) -> Result<Image> {
        let (w, h, pixel) = (self.size.0 as usize, self.size.1 as usize, picture.pixel as usize);
        let row = self.grid.0 as usize * pixel;
        let at = |x: usize, y: usize| (own.address + (y * row + x * pixel) as u64, row);
        stream.copy_block((picture.data, picture.row as usize), at(0, 0), w * pixel, h)?;
        for k in 0..self.grid.0 as usize - w {
            stream.copy_block(at(w.saturating_sub(1 + k), 0), at(w + k, 0), pixel, h)?;
        }
        for k in 0..self.grid.1 as usize - h {
            stream.copy_block(at(0, h.saturating_sub(1 + k)), at(0, h + k), row, 1)?;
        }
        Ok(Image { data: own.address, width: self.grid.0, height: self.grid.1, row: row as u32, ..*picture })
    }

    fn run(&mut self, rt: &Rt, stream: &Stream, job: &DenoiseJob, buffers: &Buffers) -> Result<()> {
        let image = |m: &Mem, (w, h): (u32, u32), pixel: usize, format| {
            assert!(m.size >= w as usize * h as usize * pixel, "the denoiser got a buffer that is too small");
            Image { data: m.address, width: w, height: h, row: w * pixel as u32, pixel: pixel as u32, format }
        };
        let (rows, columns) = (spans(self.grid.1, self.tile.1, self.overlap), spans(self.grid.0, self.tile.0, self.overlap));
        let several = rows.len() * columns.len() > 1;
        if !self.temporal && job.output == job.color && several && self.filled.is_empty() && self.history.is_empty() {
            // the next tile still needs the noisy picture
            self.history.push([self.gpu.alloc(self.size.0 as usize * self.size.1 as usize * 16)?, self.gpu.alloc(0)?]);
        }
        let color = image(buffers.get(job.color)?, self.size, 16, FLOAT4);
        let times = self.times;
        let grown = |(w, h): (u32, u32)| (w * times, h * times);
        let output = image(buffers.get(job.output)?, grown(self.size), 16, FLOAT4);
        rt.check(stream, unsafe { (self.api.average)(self.handle, stream.handle, &color, self.average.address, self.scratch.address, self.scratch.size) }, "measuring the picture")?;
        let mut input = vec![color, image(buffers.get(job.albedo)?, self.size, 16, FLOAT4), image(buffers.get(job.normal)?, self.size, 16, FLOAT4)];
        if let Some(flow) = job.flow {
            input.push(image(buffers.get(flow)?, self.size, 8, FLOAT2));
        }
        for (i, own) in input.iter_mut().zip(&self.filled) {
            *i = self.fill(stream, i, own)?;
        }
        let mut layer = Layer { input: input[0], output, previous: input[0], kind: 0 };
        let mut guides = Guides { albedo: input[1], normal: input[2], ..Default::default() };
        let use_previous = self.temporal && job.temporal && self.remembers;
        self.remembers = false;
        if self.temporal {
            let [last, now] = &self.history[..] else { unreachable!() };
            guides.flow = input[3];
            (guides.previous_inner, guides.inner) = (image(&last[1], grown(self.grid), self.inner, INNER), image(&now[1], grown(self.grid), self.inner, INNER));
            layer.output = image(&now[0], grown(self.grid), 16, FLOAT4);
            if use_previous || times > 1 {
                layer.previous = image(&last[0], grown(self.grid), 16, FLOAT4);
            }
            if !use_previous {
                last[1].clear()?;
            }
        } else if let Some(own) = self.history.first() {
            layer.output = image(&own[0], self.size, 16, FLOAT4);
        }
        let settings = Settings { intensity: 0, blend: job.blend.clamp(0.0, 1.0), average: self.average.address, use_previous: use_previous as c_uint };
        for y in &rows {
            for x in &columns {
                let part = |i: &Image, x: u32, y: u32, right: u32, bottom: u32| if i.data == 0 { *i } else { Image { data: i.data + y as u64 * i.row as u64 + x as u64 * i.pixel as u64, width: right.min(i.width) - x, height: bottom.min(i.height) - y, ..*i } };
                let input = |i: &Image| part(i, x.from, y.from, x.from + self.tile.0, y.from + self.tile.1);
                let result = |i: &Image| part(i, x.start * times, y.start * times, x.end * times, y.end * times);
                // what the network made of the last frame, as far as this tile sees
                let before = |i: &Image| if times == 1 { input(i) } else { part(i, x.from * times, y.from * times, (x.from + self.tile.0) * times, (y.from + self.tile.1) * times) };
                let l = Layer { input: input(&layer.input), previous: before(&layer.previous), output: result(&layer.output), kind: 0 };
                let g = Guides { albedo: input(&guides.albedo), normal: input(&guides.normal), flow: input(&guides.flow), previous_inner: before(&guides.previous_inner), inner: result(&guides.inner), trust: Image::default() };
                let code = unsafe { (self.api.invoke)(self.handle, stream.handle, &settings, self.state.address, self.state.size, &g, &l, 1, x.start - x.from, y.start - y.from, self.scratch.address, self.scratch.size) };
                rt.check(stream, code, "denoising")?;
            }
        }
        if self.temporal {
            self.history.swap(0, 1);
            self.remembers = true;
        }
        if let Some(own) = self.history.first() {
            let row = if self.temporal { self.grid.0 * times } else { self.size.0 } as usize * 16;
            stream.copy_block((own[0].address, row), (output.data, output.row as usize), output.row as usize, output.height as usize)?;
        }
        stream.wait("denoising")
    }
}

/// `keep` holds the network between pictures, `most` is the size of a tile. The context must be current.
pub(super) fn denoise(keep: &mut Option<Denoiser>, most: u32, rt: &Rt, stream: &Stream, buffers: &Buffers, job: &DenoiseJob) -> Result<()> {
    if job.width == 0 || job.height == 0 {
        return Ok(());
    }
    load(keep, most, rt, stream, buffers, (job.width, job.height), job.flow.is_some(), if job.double { 2 } else { 1 })?;
    let r = keep.as_mut().unwrap().run(rt, stream, job, buffers);
    if r.is_err() {
        *keep = None;
    }
    r
}

/// Get the right network ready, unless `keep` is that one already.
pub(super) fn load(keep: &mut Option<Denoiser>, most: u32, rt: &Rt, stream: &Stream, buffers: &Buffers, size: (u32, u32), temporal: bool, times: u32) -> Result<()> {
    if !keep.as_ref().is_some_and(|d| (d.size, d.temporal, d.times) == (size, temporal, times)) {
        *keep = None;
        let start = std::time::Instant::now();
        *keep = Some(Denoiser::new(rt, &buffers.gpu, stream, size, temporal, times, most / (times * times))?);
        log::debug!("denoiser loaded for {} x {}, times {times}, in {:.0} ms", size.0, size.1, start.elapsed().as_secs_f32() * 1e3);
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn tiles_cover_the_picture_once() {
    for size in (BLOCK..3000).step_by(BLOCK as usize) {
        for tile in [64, 256, 512, 1024, size].map(|t| t.min(size)) {
            let (list, border) = (spans(size, tile, 64), 64.min(tile / 4));
            assert!(list[0].start == 0 && list.last().unwrap().end == size, "{size} {tile}: {list:?}");
            assert!(list.windows(2).all(|p| p[0].end == p[1].start));
            for s in &list {
                assert!(s.start < s.end && s.from + tile <= size, "{size} {tile}: {list:?}");
                assert!((s.from == 0 || s.start - s.from >= border) && (s.from + tile == size || s.from + tile - s.end >= border), "{size} {tile}: {list:?}");
            }
        }
    }
}
