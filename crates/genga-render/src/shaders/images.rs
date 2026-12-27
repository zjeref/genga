//! Loads the pictures that programs look at: decoding, mip levels, a memory budget.

use super::{nodes::ImageKey, sky};
use genga_core::*;
use genga_kernel::svm::image::*;
use rayon::prelude::*;
use std::{
    collections::HashSet,
    io::{BufRead, Seek},
    path::{Path, PathBuf},
    sync::Arc,
};

/// A picture ready for the device: all mip levels back to back.
pub struct Picture {
    /// no two pictures ever have the same
    pub id: u64,
    pub bytes: Vec<u8>,
    /// `texels` is not set
    pub desc: ImageDesc,
}
/// Decoded, before mip levels. Colours of whole-number pixels are as in the file, floats are already
/// multiplied by alpha (that is how files store them).
pub enum Pixels {
    /// 1 or 4 channels
    U8(Vec<u8>, usize),
    U16(Vec<u16>, usize),
    F32(Vec<f32>, usize),
}
pub struct Decoded {
    pub width: usize,
    pub height: usize,
    pub pixels: Pixels,
    pub srgb: bool,
    /// the fourth channel is coverage, and not 1 everywhere
    pub alpha: bool,
}

const LARGEST: usize = 16384;

/// Read and decode a scene image. `frame` picks the file of a numbered sequence.
pub fn decode(name: &str, img: &Image, base_dir: &Path, frame: i32) -> Result<Decoded> {
    let srgb = img.colorspace == ColorSpace::Srgb;
    if img.packed.is_empty() && img.filepath.is_empty() {
        let g = img.generated.clone().ok_or_else(|| Error::invalid(format!("image \"{name}\" has no file, no packed data and is not generated")))?;
        return Ok(generated(&g));
    }
    let fail = |e: String| Error::invalid(format!("image \"{name}\": {e}"));
    let owned;
    let (bytes, path): (&[u8], String) = if !img.packed.is_empty() {
        (&img.packed, img.filepath.clone())
    } else {
        let file = file_of(img, frame);
        let p = on_disk(&file, base_dir);
        owned = std::fs::read(&p).map_err(|e| fail(format!("cannot read {}: {e}", p.display())))?;
        (&owned, file)
    };
    let mut r = reader(std::io::Cursor::new(bytes), &path).map_err(|e| fail(e.to_string()))?;
    r.no_limits();
    let d = r.decode().map_err(|e| fail(e.to_string()))?;
    let (width, height) = (d.width() as usize, d.height() as usize);
    if width == 0 || height == 0 {
        return Err(fail("the picture is empty".into()));
    }
    use image::DynamicImage::*;
    let (pixels, float) = match d {
        ImageLuma8(p) => (Pixels::U8(p.into_raw(), 1), false),
        ImageLuma16(p) => (Pixels::U16(p.into_raw(), 1), false),
        d @ (ImageRgb16(_) | ImageRgba16(_) | ImageLumaA16(_)) => (Pixels::U16(d.into_rgba16().into_raw(), 4), false),
        d @ (ImageRgb32F(_) | ImageRgba32F(_)) => (Pixels::F32(d.into_rgba32f().into_raw(), 4), true),
        d => (Pixels::U8(d.into_rgba8().into_raw(), 4), false),
    };
    let mut out = Decoded { width, height, pixels, srgb: srgb && !float, alpha: false };
    flatten_grey(&mut out);
    // for data the fourth channel is just one more number
    out.alpha = img.colorspace != ColorSpace::NonColor
        && match &out.pixels {
            Pixels::U8(p, 4) => p.par_chunks(1 << 16).any(|b| b.chunks_exact(4).any(|c| c[3] != 255)),
            Pixels::U16(p, 4) => p.par_chunks(1 << 16).any(|b| b.chunks_exact(4).any(|c| c[3] != 65535)),
            Pixels::F32(p, 4) => p.par_chunks(1 << 16).any(|b| b.chunks_exact(4).any(|c| c[3] != 1.0)),
            _ => false,
        };
    while out.width.max(out.height) > LARGEST {
        out = halve(&out);
    }
    Ok(out)
}
fn on_disk(file: &str, base_dir: &Path) -> PathBuf {
    base_dir.join(file.trim_start_matches("//"))
}
fn reader<R: BufRead + Seek>(from: R, path: &str) -> std::io::Result<image::ImageReader<R>> {
    let mut r = image::ImageReader::new(from).with_guessed_format()?;
    if r.format().is_none() {
        // TGA has no signature: believe the file name
        if let Ok(f) = image::ImageFormat::from_path(path) {
            r.set_format(f);
        }
    }
    Ok(r)
}
/// `weights` of the picture as far as the head of the file tells; a grey picture may turn out smaller.
fn measure(img: &Image, base_dir: &Path, frame: i32) -> Option<Vec<usize>> {
    fn head<R: BufRead + Seek>(from: R, path: &str) -> Option<Vec<usize>> {
        use image::ImageDecoder;
        let d = reader(from, path).ok()?.into_decoder().ok()?;
        let ((mut w, mut h), c) = (d.dimensions(), d.color_type());
        while w.max(h) > LARGEST as u32 {
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
        }
        let channels = if c.channel_count() == 1 { 1 } else { 4 };
        Some(weights(w as usize, h as usize, channels * (c.bytes_per_pixel() / c.channel_count()).min(2) as usize))
    }
    if !img.packed.is_empty() {
        return head(std::io::Cursor::new(&img.packed[..]), &img.filepath);
    }
    let file = file_of(img, frame);
    head(std::io::BufReader::new(std::fs::File::open(on_disk(&file, base_dir)).ok()?), &file)
}
/// Bytes a picture takes without its 0, 1, 2... largest levels.
fn weights(mut w: usize, mut h: usize, texel: usize) -> Vec<usize> {
    let mut all = vec![];
    loop {
        all.push(w * h * texel);
        if w.max(h) <= 1 || all.len() == 14 {
            break;
        }
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
    for i in (1..all.len()).rev() {
        all[i - 1] += all[i];
    }
    all
}
/// The file of this frame when the name ends in digits and the image is a sequence.
fn file_of(img: &Image, frame: i32) -> String {
    let f = &img.filepath;
    if img.frame_duration <= 1 {
        return f.clone();
    }
    let dot = f.rfind('.').unwrap_or(f.len());
    let digits = f[..dot].bytes().rev().take_while(|b| b.is_ascii_digit()).count();
    let Ok(first) = f[dot - digits..dot].parse::<i64>() else { return f.clone() };
    let step = (frame - img.frame_start).clamp(0, img.frame_duration as i32 - 1) as i64;
    format!("{}{:0digits$}{}", &f[..dot - digits], first + step, &f[dot..])
}
pub fn is_sequence(img: &Image) -> bool {
    img.packed.is_empty() && img.frame_duration > 1
}

/// Solid colour, or a grid of coloured cells with lines for checking UVs.
fn generated(g: &GeneratedImage) -> Decoded {
    let (w, h) = (g.width.clamp(1, LARGEST as u32) as usize, g.height.clamp(1, LARGEST as u32) as usize);
    let solid = [color::linear_to_srgb8([g.color[0], g.color[1], g.color[2]]), [(g.color[3].clamp(0.0, 1.0) * 255.0) as u8; 3]];
    if !g.uv_grid {
        // the same everywhere: one texel says it all
        return Decoded { width: 1, height: 1, pixels: Pixels::U8(vec![solid[0][0], solid[0][1], solid[0][2], solid[1][0]], 4), srgb: true, alpha: g.color[3] < 1.0 };
    }
    let cell = (w.max(h) / 8).max(1);
    let mut p = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let (cx, cy) = (x / cell, y / cell);
            let c = color::hsv_to_rgb([(cx as f32 / 8.0 + cy as f32 * 0.0625).fract(), 0.35 + 0.3 * (cy % 3) as f32 / 2.0, if (cx + cy) % 2 == 0 { 0.95 } else { 0.6 }]);
            let small = cell / 4;
            let line = x % cell == 0 || y % cell == 0 || small > 3 && (x % small == 0 || y % small == 0) && (x + y) % 4 == 0;
            let c = if line { [0.1; 3] } else { c };
            p.extend(c.map(|v| (v * 255.0) as u8));
            p.push(255);
        }
    }
    Decoded { width: w, height: h, pixels: Pixels::U8(p, 4), srgb: true, alpha: false }
}
/// Four channels that are really one need a quarter of the memory.
fn flatten_grey(d: &mut Decoded) {
    fn grey<T: Copy + PartialEq + Sync>(p: &[T], one: T) -> bool {
        p.par_chunks(1 << 16).all(|b| b.chunks_exact(4).all(|c| c[0] == c[1] && c[1] == c[2] && c[3] == one))
    }
    match &mut d.pixels {
        Pixels::U8(p, n @ 4) if grey(p, 255) => (*p, *n) = (p.chunks_exact(4).map(|c| c[0]).collect(), 1),
        Pixels::U16(p, n @ 4) if grey(p, 65535) => (*p, *n) = (p.chunks_exact(4).map(|c| c[0]).collect(), 1),
        Pixels::F32(p, n @ 4) if grey(p, 1.0) => (*p, *n) = (p.chunks_exact(4).map(|c| c[0]).collect(), 1),
        _ => {}
    }
}

/// Width, height and the linear colours of a picture, at most `largest` pixels wide and high: for quick views.
pub fn small(name: &str, img: &Image, base_dir: &Path, frame: i32, largest: usize) -> Result<(usize, usize, Vec<Vec3>)> {
    let mut d = decode(name, img, base_dir, frame)?;
    while d.width.max(d.height) > largest { d = halve(&d) }
    let light = |v: f32| if d.srgb { color::srgb_to_linear(v) } else { v };
    let table: Vec<f32> = (0..256).map(|i| light(i as f32 / 255.0)).collect();
    let of = |n: usize, i: usize, get: &dyn Fn(usize) -> f32| if n < 3 { Vec3::splat(get(i * n)) } else { vec3(get(i * n), get(i * n + 1), get(i * n + 2)) };
    let all = (0..d.width * d.height).map(|i| match &d.pixels {
        Pixels::U8(p, n) => of(*n, i, &|k| table[p[k] as usize]),
        Pixels::U16(p, n) => of(*n, i, &|k| light(p[k] as f32 / 65535.0)),
        Pixels::F32(p, n) => of(*n, i, &|k| p[k]),
    });
    Ok((d.width, d.height, all.collect()))
}

/// Half the size, averaging light (not encoded values).
pub fn halve(d: &Decoded) -> Decoded {
    let (w, h) = ((d.width / 2).max(1), (d.height / 2).max(1));
    let to_light: Vec<f32> = if d.srgb { (0..256).map(|i| color::srgb_to_linear(i as f32 / 255.0)).collect() } else { vec![] };
    fn shrink<T: Copy + Default + Send + Sync>(p: &[T], n: usize, alpha: bool, from: (usize, usize), to: (usize, usize), get: impl Fn(T, usize) -> f32 + Sync, put: impl Fn(f32, usize) -> T + Sync) -> Vec<T> {
        let ((w, h), (tw, th)) = (from, to);
        let mut out = vec![T::default(); tw * th * n];
        out.par_chunks_mut(tw * n).with_min_len((1 << 14) / tw + 1).enumerate().for_each(|(y, row)| {
            // odd sizes: spread the source rows evenly over the target
            let (y0, y1) = (y * h / th, ((y + 1) * h).div_ceil(th).min(h));
            for (x, texel) in row.chunks_exact_mut(n).enumerate() {
                let (x0, x1) = (x * w / tw, ((x + 1) * w).div_ceil(tw).min(w));
                let k = 1.0 / ((y1 - y0) * (x1 - x0)) as f32;
                let area = || (y0..y1).flat_map(|yy| (x0..x1).map(move |xx| (yy * w + xx) * n));
                let cover: f32 = if alpha { area().map(|i| get(p[i + 3], 3)).sum() } else { 0.0 };
                for (c, t) in texel.iter_mut().enumerate() {
                    *t = if cover > 0.0 && c < 3 {
                        put(area().map(|i| get(p[i + c], c) * get(p[i + 3], 3)).sum::<f32>() / cover, c)
                    } else {
                        put(area().map(|i| get(p[i + c], c)).sum::<f32>() * k, c)
                    };
                }
            }
        });
        out
    }
    let (from, to, srgb, alpha) = ((d.width, d.height), (w, h), d.srgb, d.alpha);
    let pixels = match &d.pixels {
        Pixels::U8(p, n) => {
            let one = *n == 1;
            Pixels::U8(
                shrink(p, *n, alpha, from, to, |v, c| if srgb && (c < 3 || one) { to_light[v as usize] } else { v as f32 / 255.0 }, |v, c| ((if srgb && (c < 3 || one) { color::linear_to_srgb(v) } else { v }) * 255.0 + 0.5) as u8),
                *n,
            )
        }
        Pixels::U16(p, n) => Pixels::U16(
            shrink(
                p,
                *n,
                alpha,
                from,
                to,
                |v, c| if srgb && c < 3 { color::srgb_to_linear(v as f32 / 65535.0) } else { v as f32 / 65535.0 },
                |v, c| ((if srgb && c < 3 { color::linear_to_srgb(v) } else { v }) * 65535.0 + 0.5) as u16,
            ),
            *n,
        ),
        Pixels::F32(p, n) => Pixels::F32(shrink(p, *n, false, from, to, |v, _| v, |v, _| v), *n),
    };
    Decoded { width: w, height: h, pixels, srgb, alpha: d.alpha }
}

pub fn f32_to_half(x: f32) -> u16 {
    let x = if x.is_nan() { 0.0 } else { x.clamp(-65504.0, 65504.0) };
    let (sign, a) = ((x.to_bits() >> 16 & 0x8000) as u16, x.abs());
    if a < 6.103_515_6e-5 {
        // too small for a normal half: count units of 2^-24
        return sign | (a * 16777216.0).round_ties_even() as u16;
    }
    let b = a.to_bits() + 0x0fff + (a.to_bits() >> 13 & 1);
    sign | ((b >> 13) - (112 << 10)) as u16
}

fn next_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
/// All mip levels in one block of memory.
pub fn finish(mut d: Decoded) -> Picture {
    let (format, texel) = match &d.pixels {
        Pixels::U8(_, 1) => (FORMAT_R8, 1),
        Pixels::U8(..) => (FORMAT_RGBA8, 4),
        Pixels::U16(_, 1) => (FORMAT_R16, 2),
        Pixels::U16(..) => (FORMAT_RGBA16, 8),
        Pixels::F32(_, 1) => (FORMAT_R16F, 2),
        Pixels::F32(..) => (FORMAT_RGBA16F, 8),
    };
    let mut desc = ImageDesc { texels: std::ptr::null(), width: d.width as u32, height: d.height as u32, format: format | if d.srgb { SRGB } else { 0 } | if d.alpha { ALPHA } else { 0 }, levels: 0, offset: [0; 14] };
    let mut bytes = Vec::with_capacity(d.width * d.height * texel * 4 / 3 + 64);
    loop {
        desc.offset[desc.levels as usize] = (bytes.len() / texel) as u32;
        desc.levels += 1;
        match &d.pixels {
            Pixels::U8(p, _) => bytes.extend_from_slice(p),
            Pixels::U16(p, _) => bytes.extend_from_slice(bytemuck::cast_slice(p)),
            Pixels::F32(p, _) => {
                let mut h = vec![0u16; p.len()];
                h.par_iter_mut().with_min_len(1 << 14).zip(p).for_each(|(h, x)| *h = f32_to_half(*x));
                bytes.extend_from_slice(bytemuck::cast_slice(&h));
            }
        }
        if d.width.max(d.height) <= 1 || desc.levels == 14 {
            break;
        }
        // the machine halves sizes rounding down, exactly like this
        d = halve(&d);
    }
    Picture { id: next_id(), bytes, desc }
}
/// Without its `n` largest levels.
fn cut(p: Picture, n: usize) -> Picture {
    if n == 0 {
        return p;
    }
    let d = &p.desc;
    let start = d.offset[n];
    let mut desc = ImageDesc { width: (d.width >> n).max(1), height: (d.height >> n).max(1), levels: d.levels - n as u32, ..*d };
    for i in 0..desc.levels as usize {
        desc.offset[i] = d.offset[i + n] - start;
    }
    Picture { id: next_id(), bytes: p.bytes[start as usize * texel_size(d.format)..].to_vec(), desc }
}
pub fn texel_size(format: u32) -> usize {
    match format & 7 {
        FORMAT_R8 => 1,
        FORMAT_R16 | FORMAT_R16F => 2,
        FORMAT_RGBA8 => 4,
        _ => 8,
    }
}
fn missing() -> Picture {
    finish(Decoded { width: 1, height: 1, pixels: Pixels::U8(vec![255, 0, 255, 255], 4), srgb: false, alpha: false })
}

struct Slot {
    key: ImageKey,
    /// what the picture was made from: reload when it changes
    source: Option<(Arc<Image>, i32)>,
    picture: Option<Arc<Picture>>,
    problem: Option<String>,
    /// see `weights`; empty while not known
    weights: Vec<usize>,
    /// levels left out to keep the budget
    cut: usize,
    /// used in the current scene
    used: bool,
    /// address on the device and which picture is there
    placed: Option<(u64, Arc<Picture>)>,
}
impl Slot {
    fn load(&mut self, scene: &EvalScene, frame: i32, cut_off: usize) {
        let whole = match (&self.key, &self.source) {
            (ImageKey::Sky(k), _) => finish(sky::picture(k)),
            (ImageKey::Scene(name), Some((img, _))) => match decode(name, img, &scene.base_dir, frame) {
                Ok(d) => {
                    self.problem = None;
                    finish(d)
                }
                Err(e) => {
                    let e = e.to_string();
                    if self.problem.as_ref() != Some(&e) || self.picture.is_none() {
                        (self.problem, self.picture) = (Some(e), Some(Arc::new(missing())));
                    }
                    (self.weights, self.cut) = (vec![], 0);
                    return;
                }
            },
            _ => return,
        };
        let d = &whole.desc;
        self.weights = weights(d.width as usize, d.height as usize, texel_size(d.format));
        self.cut = cut_off.min(self.weights.len() - 1);
        self.picture = Some(Arc::new(cut(whole, self.cut)));
    }
}
/// How many levels each picture has to give up so that all fit: always the one that is largest now.
fn plan(pictures: &[&[usize]], budget: usize) -> Vec<usize> {
    let mut cut = vec![0; pictures.len()];
    let mut total: usize = pictures.iter().filter_map(|w| w.first()).sum();
    let mut heap: std::collections::BinaryHeap<_> = pictures.iter().enumerate().filter(|(_, w)| w.len() > 1).map(|(i, w)| (w[0], std::cmp::Reverse(i))).collect();
    while total > budget {
        let Some((now, std::cmp::Reverse(i))) = heap.pop() else { break };
        cut[i] += 1;
        let next = pictures[i][cut[i]];
        total -= now - next;
        if cut[i] + 1 < pictures[i].len() {
            heap.push((next, std::cmp::Reverse(i)));
        }
    }
    cut
}
/// Every picture in use has a number that stays the same as long as it is in use.
#[derive(Default)]
pub struct Store {
    slots: Vec<Option<Slot>>,
    pub version: u64,
    descriptors: Option<(u64, u64)>,
}
impl Store {
    /// The number of a picture, new or old.
    pub fn slot(&mut self, key: &ImageKey) -> u32 {
        if let Some(i) = self.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.key == *key)) {
            return i as u32;
        }
        let new = Slot { key: key.clone(), source: None, picture: None, problem: None, weights: vec![], cut: 0, used: false, placed: None };
        match self.slots.iter().position(|s| s.is_none()) {
            Some(i) => {
                self.slots[i] = Some(new);
                i as u32
            }
            None => {
                self.slots.push(Some(new));
                self.slots.len() as u32 - 1
            }
        }
    }
    pub fn picture(&self, slot: u32) -> Option<&Arc<Picture>> {
        self.slots.get(slot as usize)?.as_ref()?.picture.as_ref()
    }
    /// Load what is new or changed among `used`, forget the rest. `budget` in bytes.
    pub fn update(&mut self, used: &HashSet<u32>, scene: &EvalScene, budget: usize, warnings: &mut Vec<String>) {
        let frame = scene.frame.floor() as i32;
        let pictures = |slots: &[Option<Slot>]| -> Vec<Option<*const Picture>> { slots.iter().map(|s| s.as_ref().filter(|s| s.used).and_then(|s| s.picture.as_ref().map(Arc::as_ptr))).collect() };
        let before = pictures(&self.slots);
        for (i, slot) in self.slots.iter_mut().enumerate() {
            let Some(s) = slot else { continue };
            s.used = used.contains(&(i as u32));
            if !s.used {
                // what is on a device is freed there first, by `upload`
                (s.picture, s.source) = (None, None);
                if s.placed.is_none() {
                    *slot = None;
                }
            }
        }
        let mut slots: Vec<&mut Slot> = self.slots.iter_mut().flatten().filter(|s| s.used).collect();
        // what has to be read, and how big it is
        let stale: Vec<bool> = slots
            .par_iter_mut()
            .map(|s| {
                let ImageKey::Scene(name) = &s.key else {
                    return s.picture.is_none();
                };
                let Some(img) = scene.images.get(name) else { return false };
                let at = if is_sequence(img) { frame } else { 0 };
                // what was missing may be there now
                if s.problem.is_none() && s.source.as_ref().is_some_and(|(a, f)| Arc::ptr_eq(a, img) && *f == at) {
                    return false;
                }
                s.source = Some((img.clone(), at));
                s.weights = measure(img, &scene.base_dir, frame).unwrap_or_default();
                true
            })
            .collect();
        let whole = |slots: &[&mut Slot]| -> usize { slots.iter().filter_map(|s| s.weights.first()).sum() };
        let cuts = |slots: &[&mut Slot]| plan(&slots.iter().map(|s| &s.weights[..]).collect::<Vec<_>>(), budget);
        let cut = cuts(&slots);
        slots.par_iter_mut().zip(stale).zip(cut).for_each(|((s, stale), cut)| {
            if stale || cut != s.cut {
                s.load(scene, frame, cut);
            }
        });
        // now that the true sizes are known
        let cut = cuts(&slots);
        slots.par_iter_mut().zip(cut).filter(|(s, cut)| s.cut != *cut).for_each(|(s, cut)| s.load(scene, frame, cut));

        warnings.extend(slots.iter().filter_map(|s| s.problem.clone()));
        let smaller = slots.iter().filter(|s| s.cut > 0).count();
        if smaller > 0 {
            warnings.push(format!("textures need {} MB but only {} MB are allowed: {smaller} of {} are shown smaller", whole(&slots) >> 20, budget >> 20, slots.len()));
        }
        if pictures(&self.slots) != before {
            self.version += 1;
        }
    }
    /// Send new pictures through `device` and return the address of the descriptors.
    pub fn upload(&mut self, first_key: u64, device: &mut dyn FnMut(u64, Option<&[u8]>) -> Result<u64>) -> Result<u64> {
        if let Some((v, address)) = self.descriptors {
            if v == self.version {
                return Ok(address);
            }
        }
        let mut list = Vec::with_capacity(self.slots.len().max(1));
        for (i, slot) in self.slots.iter_mut().enumerate() {
            let key = first_key + 1 + i as u64;
            let mut desc = missing().desc;
            if let Some(s) = slot {
                match &s.picture {
                    Some(p) if s.used => {
                        let there = s.placed.as_ref().filter(|(_, q)| Arc::ptr_eq(p, q)).map(|(a, _)| *a);
                        let address = match there {
                            Some(a) => a,
                            None => device(key, Some(&p.bytes))?,
                        };
                        s.placed = Some((address, p.clone()));
                        desc = ImageDesc { texels: address as *const u8, ..p.desc };
                    }
                    _ => {
                        if s.placed.is_some() {
                            device(key, None)?;
                        }
                        *slot = None;
                    }
                }
            }
            list.push(desc);
        }
        if list.is_empty() {
            list.push(missing().desc);
        }
        let bytes = unsafe { std::slice::from_raw_parts(list.as_ptr().cast::<u8>(), size_of_val(&list[..])) };
        let address = device(first_key, Some(bytes))?;
        self.descriptors = Some((self.version, address));
        Ok(address)
    }
    /// Descriptors with addresses in this process, for work the host does itself.
    pub fn on_host(&self) -> Vec<ImageDesc> {
        let nothing = || ImageDesc { texels: std::ptr::null(), ..missing().desc };
        self.slots.iter().map(|s| s.as_ref()?.picture.as_ref()).map(|p| p.map_or_else(nothing, |p| ImageDesc { texels: p.bytes.as_ptr(), ..p.desc })).collect()
    }
}
