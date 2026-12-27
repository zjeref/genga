//! Animated pictures: GIF with one good palette per scene, lossless WebP and APNG.

use crate::VideoOptions;
use image::RgbaImage;
use genga_core::{Error, Result};
use rayon::prelude::*;
use std::{
    fs::File,
    io::{BufWriter, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Animation(Option<Inner>);
struct Inner {
    path: PathBuf,
    size: (u32, u32),
    fps: f64,
    /// pictures handed in, whether used or not
    count: u64,
    kind: Kind,
    /// waiting to be encoded together
    batch: Vec<(RgbaImage, u32)>,
}
enum Kind {
    Gif { out: gif::Encoder<BufWriter<File>>, canvas: Option<Canvas> },
    /// `last` is the picture on screen before the batch
    WebP { out: BufWriter<File>, last: Option<RgbaImage>, frames: u32 },
    Apng { out: BufWriter<File>, last: Option<RgbaImage>, frames: u32, sequence: u32 },
}
/// What a GIF player shows: palette colours, and the true colours they stand for.
struct Canvas {
    source: Vec<[u8; 4]>,
}

impl Animation {
    pub fn create(path: &Path, ext: &str, o: &VideoOptions) -> Result<Animation> {
        let io = |e: std::io::Error| Error::io(path, e);
        if o.width > 65535 || o.height > 65535 || (ext == "webp" && (o.width > 16383 || o.height > 16383)) {
            return Err(Error::invalid(format!("{}x{} is too big for a .{ext} animation", o.width, o.height)));
        }
        let mut f = BufWriter::with_capacity(1 << 20, File::create(path).map_err(io)?);
        let kind = match ext {
            "gif" => {
                let mut out = gif::Encoder::new(f, o.width as u16, o.height as u16, &[]).map_err(|e| Error::other(e.to_string()))?;
                out.set_repeat(gif::Repeat::Infinite).map_err(|e| Error::other(e.to_string()))?;
                Kind::Gif { out, canvas: None }
            }
            "webp" => {
                f.write_all(b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x12\0\0\0").map_err(io)?;
                f.write_all(&(o.width - 1).to_le_bytes()[..3]).map_err(io)?;
                f.write_all(&(o.height - 1).to_le_bytes()[..3]).map_err(io)?;
                f.write_all(b"ANIM\x06\0\0\0\0\0\0\0\0\0").map_err(io)?;
                Kind::WebP { out: f, last: None, frames: 0 }
            }
            _ => {
                f.write_all(b"\x89PNG\r\n\x1a\n").map_err(io)?;
                chunk(&mut f, b"IHDR", &[&o.width.to_be_bytes()[..], &o.height.to_be_bytes(), &[8, 6, 0, 0, 0]].concat()).map_err(io)?;
                chunk(&mut f, b"acTL", &[0; 8]).map_err(io)?; // filled in at the end
                Kind::Apng { out: f, last: None, frames: 0, sequence: 0 }
            }
        };
        let fps = crate::mp4::rational(o.fps);
        Ok(Animation(Some(Inner { path: path.into(), size: (o.width, o.height), fps: fps.0 as f64 / fps.1 as f64, count: 0, kind, batch: vec![] })))
    }
    pub fn write(&mut self, p: &RgbaImage) -> Result<()> {
        self.0.as_mut().expect("open").write(p)
    }
    pub fn finish(mut self) -> Result<()> {
        self.0.take().expect("open").finish()
    }
}
impl Inner {
    fn write(&mut self, p: &RgbaImage) -> Result<()> {
        // time in ticks: 1/100 s for GIF, 1/1000 s otherwise. Players show nothing faster than 2/100 s
        let (tick, least) = if matches!(self.kind, Kind::Gif { .. }) { (100.0, 2) } else { (1000.0, 10) };
        let at = |n: u64| (n as f64 * tick / self.fps).round() as u32;
        let step = (least as f64 * self.fps / tick).ceil().max(1.0) as u64;
        let n = self.count;
        self.count += 1;
        if n % step != 0 {
            return Ok(());
        }
        let time = at(n + step) - at(n);
        let limit = (256 << 20) / (self.size.0 as usize * self.size.1 as usize * 4);
        let gif = matches!(self.kind, Kind::Gif { .. });
        let full = self.batch.len() >= if gif { limit.clamp(4, 96) } else { rayon::current_num_threads().min(limit.max(1)) };
        if full || (gif && self.batch.last().is_some_and(|l| is_cut(&l.0, p))) {
            self.flush()?;
        }
        self.batch.push((p.clone(), time));
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        let batch = std::mem::take(&mut self.batch);
        if batch.is_empty() {
            return Ok(());
        }
        let io = |e: std::io::Error| Error::io(&self.path, e);
        match &mut self.kind {
            Kind::Gif { out, canvas } => gif_scene(out, canvas, &batch).map_err(|e| Error::io(&self.path, e)),
            Kind::WebP { out, last, frames } => {
                let done: Vec<_> = pairs(last, &batch).into_par_iter().map(|(before, (p, time))| {
                    let (x, y, w, h) = before.map_or((0, 0, p.width(), p.height()), |b| changed(b, p));
                    let (x0, y0) = (x & !1, y & !1); // offsets are stored halved
                    let part = image::imageops::crop_imm(p, x0, y0, w + x - x0, h + y - y0).to_image();
                    let mut file = vec![];
                    image_webp::WebPEncoder::new(&mut file).encode(&part, part.width(), part.height(), image_webp::ColorType::Rgba8).map_err(|e| Error::other(e.to_string()))?;
                    let at = file.windows(4).position(|w| w == b"VP8L").ok_or_else(|| Error::other("the WebP encoder wrote no picture"))?;
                    let n = u32::from_le_bytes(file[at + 4..at + 8].try_into().unwrap()) as usize;
                    let image = &file[at..(at + 8 + n.next_multiple_of(2)).min(file.len())];
                    let mut v = vec![];
                    for n in [x0 / 2, y0 / 2, part.width() - 1, part.height() - 1, *time] {
                        v.extend(&n.to_le_bytes()[..3]);
                    }
                    v.push(2); // replace, do not blend
                    v.extend(image);
                    Ok(v)
                }).collect::<Result<_>>()?;
                for v in &done {
                    out.write_all(b"ANMF").map_err(io)?;
                    out.write_all(&(v.len() as u32).to_le_bytes()).map_err(io)?;
                    out.write_all(v).map_err(io)?;
                }
                *frames += done.len() as u32;
                *last = batch.into_iter().next_back().map(|b| b.0);
                Ok(())
            }
            Kind::Apng { out, last, frames, sequence } => {
                let done: Vec<_> = pairs(last, &batch).into_par_iter().map(|(before, (p, time))| {
                    let (x, y, w, h) = before.map_or((0, 0, p.width(), p.height()), |b| changed(b, p));
                    let part = image::imageops::crop_imm(p, x, y, w, h).to_image();
                    let mut file = vec![];
                    let mut e = png::Encoder::new(&mut file, w, h);
                    e.set_color(png::ColorType::Rgba);
                    e.set_compression(png::Compression::Balanced);
                    e.write_header().and_then(|mut e| e.write_image_data(&part)).map_err(|e| Error::other(e.to_string()))?;
                    let mut data = vec![];
                    let mut at = 8;
                    while at + 12 <= file.len() {
                        let n = u32::from_be_bytes(file[at..at + 4].try_into().unwrap()) as usize;
                        if &file[at + 4..at + 8] == b"IDAT" {
                            data.extend(&file[at + 8..at + 8 + n]);
                        }
                        at += 12 + n;
                    }
                    let mut control = vec![];
                    for v in [w, h, x, y] {
                        control.extend(v.to_be_bytes());
                    }
                    control.extend((*time as u16).to_be_bytes());
                    control.extend(1000u16.to_be_bytes());
                    control.extend([0, 0]); // keep, replace
                    Ok((control, data))
                }).collect::<Result<_>>()?;
                for (control, data) in &done {
                    chunk(out, b"fcTL", &[&sequence.to_be_bytes()[..], control].concat()).map_err(io)?;
                    *sequence += 1;
                    if *frames == 0 {
                        chunk(out, b"IDAT", data).map_err(io)?;
                    } else {
                        chunk(out, b"fdAT", &[&sequence.to_be_bytes()[..], data].concat()).map_err(io)?;
                        *sequence += 1;
                    }
                    *frames += 1;
                }
                *last = batch.into_iter().next_back().map(|b| b.0);
                Ok(())
            }
        }
    }
    fn finish(mut self) -> Result<()> {
        self.flush()?;
        let done = |mut f: BufWriter<File>, at: u64, bytes: &dyn Fn(u64) -> Vec<u8>| -> std::io::Result<()> {
            let end = f.stream_position()?;
            f.seek(SeekFrom::Start(at))?;
            f.write_all(&bytes(end))?;
            f.flush()
        };
        match self.kind {
            Kind::Gif { out, .. } => out.into_inner().map_err(std::io::Error::other).and_then(|mut f| f.flush()),
            Kind::WebP { out, .. } => done(out, 4, &|end| (end as u32 - 8).to_le_bytes().to_vec()),
            Kind::Apng { mut out, frames, .. } => chunk(&mut out, b"IEND", &[]).and_then(|_| {
                let mut c = vec![];
                chunk(&mut c, b"acTL", &[&frames.to_be_bytes()[..], &[0; 4]].concat())?;
                done(out, 33, &|_| c.clone())
            }),
        }
        .map_err(|e| Error::io(&self.path, e))
    }
}
fn pairs<'a>(last: &'a Option<RgbaImage>, batch: &'a [(RgbaImage, u32)]) -> Vec<(Option<&'a RgbaImage>, &'a (RgbaImage, u32))> {
    batch.iter().enumerate().map(|(i, b)| (if i == 0 { last.as_ref() } else { Some(&batch[i - 1].0) }, b)).collect()
}
fn chunk(f: &mut impl Write, kind: &[u8; 4], data: &[u8]) -> std::io::Result<()> {
    f.write_all(&(data.len() as u32).to_be_bytes())?;
    f.write_all(kind)?;
    f.write_all(data)?;
    let crc = kind.iter().chain(data).fold(!0u32, |c, b| CRC[(c as u8 ^ b) as usize] ^ (c >> 8));
    f.write_all(&(!crc).to_be_bytes())
}
const CRC: [u32; 256] = {
    let mut t = [0; 256];
    let mut i = 0;
    while i < 256 {
        let (mut c, mut k) = (i as u32, 0);
        while k < 8 {
            c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};
/// Box around the pixels that differ; one pixel when nothing does.
fn changed(a: &RgbaImage, b: &RgbaImage) -> (u32, u32, u32, u32) {
    let w = a.width() as usize * 4;
    let mut r = (u32::MAX, u32::MAX, 0, 0);
    for (y, (p, q)) in a.chunks_exact(w).zip(b.chunks_exact(w)).enumerate() {
        if p != q {
            let first = p.chunks_exact(4).zip(q.chunks_exact(4)).position(|(p, q)| p != q).unwrap() as u32;
            let last = w as u32 / 4 - 1 - p.chunks_exact(4).rev().zip(q.chunks_exact(4).rev()).position(|(p, q)| p != q).unwrap() as u32;
            r = (r.0.min(first), r.1.min(y as u32), r.2.max(last), y as u32);
        }
    }
    if r.0 == u32::MAX { (0, 0, 1, 1) } else { (r.0, r.1, r.2 - r.0 + 1, r.3 - r.1 + 1) }
}

/// Did most of the picture change its colours?
fn is_cut(a: &RgbaImage, b: &RgbaImage) -> bool {
    let histogram = |p: &RgbaImage| {
        let mut h = [0f32; 512];
        let pixels: Vec<_> = p.chunks_exact(4).step_by((p.len() / 4 / 4096).max(1)).collect();
        pixels.iter().for_each(|p| h[(p[0] as usize >> 5) << 6 | (p[1] as usize >> 5) << 3 | p[2] as usize >> 5] += 1.0 / pixels.len() as f32);
        h
    };
    let (a, b) = (histogram(a), histogram(b));
    a.iter().zip(&b).map(|(a, b)| (a - b).abs()).sum::<f32>() > 0.8
}

// ------------------------------------------------------------------ GIF colours

/// Perceptual colour (Oklab), so that palette colours go where the eye sees differences.
fn lab(c: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = c.map(|v| genga_core::color::srgb_to_linear(v / 255.0));
    let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
    [0.21045426 * l + 0.7936178 * m - 0.004072047 * s, 1.9779985 * l - 2.4285922 * m + 0.4505937 * s, 0.025904037 * l + 0.78277177 * m - 0.80867577 * s]
}
fn unlab([l, a, b]: [f32; 3]) -> [u8; 3] {
    let (x, y, z) = ((l + 0.39633778 * a + 0.21580376 * b).powi(3), (l - 0.105561346 * a - 0.06385417 * b).powi(3), (l - 0.08948418 * a - 1.2914855 * b).powi(3));
    genga_core::color::linear_to_srgb8([4.0767417 * x - 3.3077116 * y + 0.23096993 * z, -1.268438 * x + 2.6097574 * y - 0.34131938 * z, -0.0041960863 * x - 0.7034186 * y + 1.7076147 * z])
}
fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum()
}

/// At most `n` colours for all pictures of a scene: median cut, then a few rounds of k-means.
fn palette(pictures: &[&RgbaImage], n: usize) -> Vec<[f32; 3]> {
    // 5 bits per channel, keeping sums so that flat colours stay exact
    let total: usize = pictures.iter().map(|p| p.len() / 4).sum();
    let step = (total / 4_000_000).max(1);
    let bins = pictures
        .par_iter()
        .map(|p| {
            let mut h = vec![[0u32; 4]; 1 << 15];
            for p in p.chunks_exact(4).step_by(step).filter(|p| p[3] >= 128) {
                let b = &mut h[(p[0] as usize >> 3) << 10 | (p[1] as usize >> 3) << 5 | p[2] as usize >> 3];
                (0..3).for_each(|i| b[i] += p[i] as u32);
                b[3] += 1;
            }
            h
        })
        .reduce(
            || vec![[0; 4]; 1 << 15],
            |mut a, b| {
                a.iter_mut().zip(b).for_each(|(a, b)| (0..4).for_each(|i| a[i] += b[i]));
                a
            },
        );
    // rare colours count more than their share, or small bright things would lose theirs
    let mut points: Vec<([f32; 3], f32)> = bins.iter().filter(|b| b[3] > 0).map(|b| (lab([0, 1, 2].map(|i| b[i] as f32 / b[3] as f32)), (b[3] as f32).powf(0.6))).collect();
    if points.is_empty() {
        return vec![[0.0; 3]];
    }
    let mut boxes: Vec<(usize, usize)> = vec![(0, points.len())];
    let spread = |p: &[([f32; 3], f32)]| {
        let w: f32 = p.iter().map(|x| x.1).sum();
        let var = [0, 1, 2].map(|i| {
            let m = p.iter().map(|x| x.0[i] * x.1).sum::<f32>() / w;
            p.iter().map(|x| (x.0[i] - m).powi(2) * x.1).sum::<f32>()
        });
        let axis = if var[0] >= var[1] && var[0] >= var[2] { 0 } else if var[1] >= var[2] { 1 } else { 2 };
        (var[axis], axis)
    };
    let mut scores = vec![spread(&points)];
    while boxes.len() < n.min(points.len()) {
        let k = (0..boxes.len()).filter(|k| boxes[*k].1 - boxes[*k].0 > 1).max_by(|a, b| scores[*a].0.total_cmp(&scores[*b].0));
        let Some(k) = k else { break };
        let (a, b) = boxes[k];
        let axis = scores[k].1;
        points[a..b].sort_by(|x, y| x.0[axis].total_cmp(&y.0[axis]));
        let half = points[a..b].iter().map(|p| p.1).sum::<f32>() / 2.0;
        let mut sum = 0.0;
        let cut = a + 1 + points[a..b - 1].iter().position(|p| { sum += p.1; sum >= half }).unwrap_or(b - a - 2).min(b - a - 2);
        boxes[k] = (a, cut);
        boxes.push((cut, b));
        scores[k] = spread(&points[a..cut]);
        scores.push(spread(&points[cut..b]));
    }
    let mut colours: Vec<[f32; 3]> = boxes
        .iter()
        .map(|(a, b)| {
            let w: f32 = points[*a..*b].iter().map(|p| p.1).sum();
            [0, 1, 2].map(|i| points[*a..*b].iter().map(|p| p.0[i] * p.1).sum::<f32>() / w)
        })
        .collect();
    for _ in 0..6 {
        let near: Vec<usize> = points.par_iter().with_min_len(256).map(|p| nearest(&colours, p.0).0).collect();
        let mut sums = vec![[0f32; 4]; colours.len()];
        for (p, k) in points.iter().zip(near) {
            (0..3).for_each(|i| sums[k][i] += p.0[i] * p.1);
            sums[k][3] += p.1;
        }
        colours.iter_mut().zip(&sums).filter(|(_, s)| s[3] > 0.0).for_each(|(c, s)| *c = [0, 1, 2].map(|i| s[i] / s[3]));
    }
    colours
}
fn nearest(colours: &[[f32; 3]], c: [f32; 3]) -> (usize, f32) {
    colours.iter().enumerate().fold((0, f32::MAX), |b, (i, p)| {
        let d = dist(*p, c);
        if d < b.1 { (i, d) } else { b }
    })
}
/// For every colour (6 bits per channel): two palette entries and how much of the second to mix in.
fn mixing_table(colours: &[[f32; 3]]) -> Vec<[u8; 3]> {
    (0..1usize << 18)
        .into_par_iter()
        .with_min_len(1024)
        .map(|k| {
            let c = lab([k >> 12, k >> 6 & 63, k & 63].map(|v| (v * 255) as f32 / 63.0));
            let (a, da) = nearest(colours, c);
            let from = colours[a];
            let mut best = (da, a, 0.0);
            for (j, to) in colours.iter().enumerate() {
                let d = dist(*to, from);
                // far apart colours make a visible pattern
                if j == a || d * 0.06 >= best.0 {
                    continue;
                }
                let t = ((0..3).map(|i| (c[i] - from[i]) * (to[i] - from[i])).sum::<f32>() / d).clamp(0.0, 0.5);
                let e = dist([0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * t), c) + d * 0.06;
                if e < best.0 && t > 0.03 {
                    best = (e, j, t);
                }
            }
            [a as u8, best.1 as u8, (best.2 * 64.0) as u8]
        })
        .collect()
}
const BAYER: [[u8; 8]; 8] = {
    let mut m = [[0; 8]; 8];
    let mut y = 0;
    while y < 8 {
        let mut x = 0;
        while x < 8 {
            let (mut v, mut bit) = (0, 0);
            while bit < 3 {
                let (a, b) = (x >> bit & 1, y >> bit & 1);
                v = v << 2 | ((a ^ b) << 1 | b);
                bit += 1;
            }
            m[y][x] = v as u8;
            x += 1;
        }
        y += 1;
    }
    m
};

fn gif_scene(out: &mut gif::Encoder<BufWriter<File>>, canvas: &mut Option<Canvas>, batch: &[(RgbaImage, u32)]) -> std::io::Result<()> {
    let pictures: Vec<&RgbaImage> = batch.iter().map(|b| &b.0).collect();
    let see_through = pictures.par_iter().any(|p| p.iter().skip(3).step_by(4).any(|a| *a < 128));
    let colours = palette(&pictures, 255);
    let table = mixing_table(&colours);
    const CLEAR: u8 = 255;
    let mut rgb: Vec<u8> = colours.iter().flat_map(|c| unlab(*c)).collect();
    rgb.resize(768, 0);
    let (w, h) = (pictures[0].width() as usize, pictures[0].height() as usize);
    for (p, time) in batch {
        let pixel = |x: usize, y: usize, p: &[u8]| -> u8 {
            if p[3] < 128 {
                return CLEAR;
            }
            let six = |v: u8| (v as usize * 63 + 127) / 255;
            let [a, b, t] = table[six(p[0]) << 12 | six(p[1]) << 6 | six(p[2])];
            if BAYER[y & 7][x & 7] < t { b } else { a }
        };
        let mut index = vec![CLEAR; w * h];
        let mut dispose = gif::DisposalMethod::Keep;
        let mut area = (0, 0, w, h);
        if see_through {
            // holes can only be shown by clearing the picture before the next one
            dispose = gif::DisposalMethod::Background;
            index.par_chunks_mut(w).zip(p.par_chunks_exact(w * 4)).enumerate().for_each(|(y, (o, s))| o.iter_mut().zip(s.chunks_exact(4)).enumerate().for_each(|(x, (o, p))| *o = pixel(x, y, p)));
            *canvas = None;
        } else {
            let first = canvas.is_none();
            let c = canvas.get_or_insert_with(|| Canvas { source: vec![[0; 4]; w * h] });
            // what looks the same stays: small files and no crawling dither
            let rows: Vec<Option<(usize, usize)>> = index
                .par_chunks_mut(w)
                .zip(p.par_chunks_exact(w * 4))
                .zip(c.source.par_chunks_mut(w))
                .enumerate()
                .map(|(y, ((o, s), old))| {
                    let mut span = None;
                    for (x, ((o, p), old)) in o.iter_mut().zip(s.chunks_exact(4)).zip(old).enumerate() {
                        if first || (0..3).any(|i| p[i].abs_diff(old[i]) > 2) {
                            *old = [p[0], p[1], p[2], 255];
                            *o = pixel(x, y, p);
                            span = Some((span.map_or(x, |s: (usize, usize)| s.0), x + 1));
                        }
                    }
                    span
                })
                .collect();
            let top = rows.iter().position(|r| r.is_some()).unwrap_or(0);
            let bottom = rows.iter().rposition(|r| r.is_some()).map_or(1, |b| b + 1);
            let left = rows.iter().flatten().map(|r| r.0).min().unwrap_or(0);
            let right = rows.iter().flatten().map(|r| r.1).max().unwrap_or(1);
            area = (left, top, right - left, bottom - top);
        }
        let (x, y, aw, ah) = area;
        let part: Vec<u8> = index.chunks_exact(w).skip(y).take(ah).flat_map(|r| &r[x..x + aw]).copied().collect();
        let frame = gif::Frame { delay: *time as u16, dispose, transparent: Some(CLEAR), top: y as u16, left: x as u16, width: aw as u16, height: ah as u16, palette: Some(rgb.clone()), buffer: part.into(), ..Default::default() };
        out.write_frame(&frame).map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lab_round_trip() {
        for c in [[0, 0, 0], [255, 255, 255], [200, 30, 90], [3, 250, 128]] {
            assert_eq!(unlab(lab(c.map(|v: i32| v as f32))).map(|v| v as i32), c);
        }
    }
    #[test]
    fn few_colours_stay_exact() {
        let p = RgbaImage::from_fn(40, 40, |x, y| image::Rgba(if x < 20 { [250, 10, 77, 255] } else if y < 20 { [0, 0, 0, 255] } else { [13, 200, 201, 255] }));
        let c = palette(&[&p], 255);
        assert_eq!(c.len(), 3);
        let mut c: Vec<_> = c.into_iter().map(unlab).collect();
        c.sort();
        assert_eq!(c, [[0, 0, 0], [13, 200, 201], [250, 10, 77]]);
    }
    #[test]
    fn changed_box() {
        let a = RgbaImage::new(10, 8);
        let mut b = a.clone();
        assert_eq!(changed(&a, &b), (0, 0, 1, 1));
        b.put_pixel(3, 2, image::Rgba([1; 4]));
        b.put_pixel(7, 5, image::Rgba([1; 4]));
        assert_eq!(changed(&a, &b), (3, 2, 5, 4));
    }
}
