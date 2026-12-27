//! MP4 files: writing (index at the front, edit lists so that sound and picture start together) and
//! the little reading needed for movie strips and gapless sound.

use genga_core::{Error, Result};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

/// How a frame rate is written down exactly: 24 -> 24000/1000, 23.976 -> 24000/1001.
pub fn rational(fps: f32) -> (u32, u32) {
    let fps = if fps.is_finite() && fps > 0.0 { fps.min(1000.0) as f64 } else { 24.0 };
    let whole = fps.round();
    if (fps - whole).abs() < 1e-4 {
        return (whole as u32 * 1000, 1000);
    }
    let ntsc = (fps * 1.001).round();
    if (fps - ntsc / 1.001).abs() < 2e-3 && ntsc >= 1.0 {
        return (ntsc as u32 * 1000, 1001);
    }
    ((fps * 1000.0).round().max(1.0) as u32, 1000)
}

pub fn bx(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let n = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut v = Vec::with_capacity(n);
    v.extend((n as u32).to_be_bytes());
    v.extend(kind);
    parts.iter().for_each(|p| v.extend(*p));
    v
}
fn be32(v: impl IntoIterator<Item = u32>) -> Vec<u8> {
    v.into_iter().flat_map(u32::to_be_bytes).collect()
}
/// MPEG-4 descriptor
fn desc(tag: u8, body: &[u8]) -> Vec<u8> {
    let n = body.len();
    let mut v = vec![tag, 0x80 | (n >> 21) as u8 & 0x7f, 0x80 | (n >> 14) as u8 & 0x7f, 0x80 | (n >> 7) as u8 & 0x7f, (n & 0x7f) as u8];
    v.extend(body);
    v
}
const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

pub struct Track {
    video: Option<(u32, u32)>,
    timescale: u32,
    /// ticks per sample
    delta: u32,
    /// the `stsd` entry
    entry: Vec<u8>,
    /// decoder delay in ticks, cut off by the edit list
    skip: u32,
    /// playing time in ticks; `None` = all samples
    length: Option<u64>,
    sizes: Vec<u32>,
    /// number of the picture each sample shows (they are stored in decoding order)
    order: Vec<u32>,
    sync: Vec<u32>,
    /// (offset in the payload, samples)
    chunks: Vec<(u64, u32)>,
}
impl Track {
    pub fn video(width: u32, height: u32, fps: f32) -> Track {
        let (timescale, delta) = rational(fps);
        Track { video: Some((width, height)), timescale, delta, entry: vec![], skip: 0, length: None, sizes: vec![], order: vec![], sync: vec![], chunks: vec![] }
    }
    /// Needed before `finish`: the sample entry (`avc1`...) and its configuration box (`avcC`...).
    pub fn set_codec(&mut self, kind: &[u8; 4], config: &[u8]) {
        let (width, height) = self.video.expect("a video track");
        let mut e = vec![0, 0, 0, 0, 0, 0, 0, 1];
        e.extend([0; 16]);
        e.extend((width as u16).to_be_bytes());
        e.extend((height as u16).to_be_bytes());
        e.extend(be32([0x48_0000, 0x48_0000, 0]));
        e.extend([0, 1]);
        e.extend([0; 32]);
        e.extend([0, 24, 0xff, 0xff]);
        // BT.709 primaries, transfer and matrix, limited range; square pixels
        let colr = bx(b"colr", &[b"nclx", &[0, 1, 0, 1, 0, 1, 0]]);
        self.entry = bx(kind, &[&e, config, &colr, &bx(b"pasp", &[&be32([1, 1])])]);
    }
    /// `asc`: AudioSpecificConfig. `skip` samples of encoder delay, then `length` real ones.
    pub fn aac(asc: &[u8], rate: u32, channels: u16, bitrate: u32, skip: u32, length: u64) -> Track {
        let dec = desc(4, &[&[0x40, 0x15, 0, 0x18, 0][..], &be32([bitrate * 3 / 2, bitrate]), &desc(5, asc)].concat());
        let esds = bx(b"esds", &[&[0; 4], &desc(3, &[&[0, 0, 0][..], &dec, &desc(6, &[2])].concat())]);
        let mut e = vec![0, 0, 0, 0, 0, 0, 0, 1];
        e.extend([0; 8]);
        e.extend(channels.to_be_bytes());
        e.extend([0, 16, 0, 0, 0, 0]);
        e.extend((rate << 16).to_be_bytes());
        Track { video: None, timescale: rate, delta: 1024, entry: bx(b"mp4a", &[&e, &esds]), skip, length: Some(length), sizes: vec![], order: vec![], sync: vec![], chunks: vec![] }
    }
    /// How far the shown picture may lag behind the decoded one.
    fn reorder(&self) -> u32 {
        self.order.iter().enumerate().map(|(i, o)| (i as i64 - *o as i64).max(0) as u32).max().unwrap_or(0)
    }
    fn trak(&self, id: u32, movie_scale: u32, base: u64, wide: bool) -> (Vec<u8>, u64) {
        let n = self.sizes.len() as u32;
        let media = n as u64 * self.delta as u64;
        let skip = if self.video.is_some() { self.reorder() * self.delta } else { self.skip };
        let shown = self.length.unwrap_or(media).min(media.saturating_sub(self.skip as u64));
        let length = (shown as u128 * movie_scale as u128 + self.timescale as u128 / 2) as u64 / self.timescale as u64;
        let (w, h) = self.video.unwrap_or((0, 0));
        let audio = self.video.is_none();
        let mut tkhd = be32([3, 0, 0, id, 0, length as u32, 0, 0, if audio { 1 } else { 0 }, if audio { 0x100_0000 } else { 0 }]);
        tkhd.extend(be32(MATRIX));
        tkhd.extend(be32([w << 16, h << 16]));
        let elst = bx(b"elst", &[&be32([0, 1, length as u32, skip, 0x10000])]);
        let mdhd = bx(b"mdhd", &[&be32([0, 0, 0, self.timescale, media as u32, 0x55c4_0000])]); // "und"
        let (kind, name, head) = if audio { (b"soun", &b"Genga Sound\0"[..], bx(b"smhd", &[&[0; 8]])) } else { (b"vide", &b"Genga Video\0"[..], bx(b"vmhd", &[&be32([1, 0, 0])])) };
        let hdlr = bx(b"hdlr", &[&[0; 8], kind, &[0; 12], name]);
        let dinf = bx(b"dinf", &[&bx(b"dref", &[&be32([0, 1]), &bx(b"url ", &[&be32([1])])])]);
        let mut stbl = vec![bx(b"stsd", &[&be32([0, 1]), &self.entry]), bx(b"stts", &[&be32([0, 1, n, self.delta])])];
        if !audio {
            if skip > 0 {
                let mut runs: Vec<(u32, u32)> = vec![];
                for (i, o) in self.order.iter().enumerate() {
                    let off = (*o as i64 - i as i64) as i32 * self.delta as i32 + skip as i32;
                    match runs.last_mut() {
                        Some((c, v)) if *v == off as u32 => *c += 1,
                        _ => runs.push((1, off as u32)),
                    }
                }
                stbl.push(bx(b"ctts", &[&be32([0, runs.len() as u32].into_iter().chain(runs.into_iter().flat_map(|(a, b)| [a, b])))]));
            }
            stbl.push(bx(b"stss", &[&be32([0, self.sync.len() as u32]), &be32(self.sync.iter().copied())]));
        } else {
            // the first packet only warms the decoder up
            stbl.push(bx(b"sgpd", &[&be32([0x100_0000]), b"roll", &be32([2, 1]), &(-1i16).to_be_bytes()]));
            stbl.push(bx(b"sbgp", &[&be32([0]), b"roll", &be32([1, n, 1])]));
        }
        let mut stsc: Vec<u32> = vec![];
        for (i, c) in self.chunks.iter().enumerate() {
            if stsc.is_empty() || stsc[stsc.len() - 2] != c.1 {
                stsc.extend([i as u32 + 1, c.1, 1]);
            }
        }
        stbl.push(bx(b"stsc", &[&be32([0, stsc.len() as u32 / 3]), &be32(stsc)]));
        stbl.push(bx(b"stsz", &[&be32([0, 0, n]), &be32(self.sizes.iter().copied())]));
        let count = be32([0, self.chunks.len() as u32]);
        stbl.push(if wide { bx(b"co64", &[&count, &self.chunks.iter().flat_map(|c| (c.0 + base).to_be_bytes()).collect::<Vec<_>>()]) } else { bx(b"stco", &[&count, &be32(self.chunks.iter().map(|c| (c.0 + base) as u32))]) });
        let minf = bx(b"minf", &[&head, &dinf, &bx(b"stbl", &[&stbl.concat()])]);
        (bx(b"trak", &[&bx(b"tkhd", &[&tkhd]), &bx(b"edts", &[&elst]), &bx(b"mdia", &[&mdhd, &hdlr, &minf])]), length)
    }
}

pub struct Writer {
    file: std::io::BufWriter<File>,
    ftyp: u64,
    len: u64,
    last: usize,
    pub tracks: Vec<Track>,
}
impl Writer {
    /// `brands`: the codec's brand ("avc1", "av01"...).
    pub fn create(path: &Path, brand: &[u8; 4], quicktime: bool, tracks: Vec<Track>) -> std::io::Result<Writer> {
        let f = File::options().read(true).write(true).create(true).truncate(true).open(path)?;
        let mut file = std::io::BufWriter::with_capacity(1 << 20, f);
        let ftyp = if quicktime { bx(b"ftyp", &[b"qt  ", &be32([0x200]), b"qt  "]) } else { bx(b"ftyp", &[b"isom", &be32([0x200]), b"isom", b"iso6", brand, b"mp41"]) };
        file.write_all(&ftyp)?;
        // room for a 64-bit size, should the film get that big
        file.write_all(&bx(b"free", &[]))?;
        file.write_all(&bx(b"mdat", &[]))?;
        Ok(Writer { file, ftyp: ftyp.len() as u64, len: 0, last: usize::MAX, tracks })
    }
    /// `order`: number of the picture, for tracks stored in decoding order.
    pub fn sample(&mut self, track: usize, data: &[u8], key: bool, order: u32) -> std::io::Result<()> {
        let t = &mut self.tracks[track];
        if self.last != track {
            t.chunks.push((self.len, 0));
            self.last = track;
        }
        t.chunks.last_mut().unwrap().1 += 1;
        t.sizes.push(data.len() as u32);
        if t.video.is_some() {
            t.order.push(order);
            if key {
                t.sync.push(t.sizes.len() as u32);
            }
        }
        self.len += data.len() as u64;
        self.file.write_all(data)
    }
    /// Playing time of a track so far, for interleaving.
    pub fn seconds(&self, track: usize) -> f64 {
        let t = &self.tracks[track];
        t.sizes.len() as f64 * t.delta as f64 / t.timescale as f64
    }
    pub fn finish(mut self) -> std::io::Result<()> {
        let scale = self.tracks[0].timescale;
        let build = |base: u64, wide: bool| {
            let traks: Vec<_> = self.tracks.iter().filter(|t| !t.sizes.is_empty()).enumerate().map(|(i, t)| t.trak(i as u32 + 1, scale, base, wide)).collect();
            let length = traks.iter().map(|t| t.1).max().unwrap_or(0);
            let mut mvhd = be32([0, 0, 0, scale, length as u32, 0x10000, 0x100_0000, 0, 0]);
            mvhd.extend(be32(MATRIX));
            mvhd.extend(be32([0, 0, 0, 0, 0, 0, traks.len() as u32 + 1]));
            let tool = bx(b"\xa9too", &[&bx(b"data", &[&be32([1, 0]), b"Genga"])]);
            let meta = bx(b"meta", &[&[0; 4], &bx(b"hdlr", &[&[0; 8], b"mdirappl", &[0; 9]]), &bx(b"ilst", &[&tool])]);
            bx(b"moov", &[&bx(b"mvhd", &[&mvhd]), &traks.into_iter().flat_map(|t| t.0).collect::<Vec<_>>(), &bx(b"udta", &[&meta])])
        };
        let wide = self.ftyp + self.len + (1 << 26) > u32::MAX as u64;
        let index = build(0, wide).len() as u64;
        let moov = build(self.ftyp + index + 16, wide);
        self.file.flush()?;
        let mut f = self.file.into_inner().map_err(|e| e.into_error())?;
        f.seek(SeekFrom::Start(self.ftyp))?;
        if self.len + 8 > u32::MAX as u64 {
            f.write_all(&be32([1]))?;
            f.write_all(b"mdat")?;
            f.write_all(&(self.len + 16).to_be_bytes())?;
        } else {
            f.write_all(&bx(b"free", &[]))?;
            f.write_all(&be32([self.len as u32 + 8]))?;
            f.write_all(b"mdat")?;
        }
        // make room for the index at the front
        crate::webm::shift(&mut f, self.ftyp, self.ftyp + 16 + self.len, index)?;
        f.seek(SeekFrom::Start(self.ftyp))?;
        f.write_all(&moov)?;
        f.flush()
    }
}

// ------------------------------------------------------------------ reading

/// A track of an existing file.
#[derive(Debug, Default, Clone)]
pub struct Info {
    /// `vide`, `soun`...
    pub handler: [u8; 4],
    /// `avc1`, `mp4a`...
    pub codec: [u8; 4],
    /// boxes inside the sample entry (`avcC`...)
    pub config: Vec<([u8; 4], Vec<u8>)>,
    pub width: u32,
    pub height: u32,
    pub timescale: u32,
    /// (offset, size, decode time, presentation time, key), decoding order, times in ticks and with
    /// the edit list applied
    pub samples: Vec<Sample>,
    /// start of the shown part in ticks (media time of the first edit) and its length in seconds
    pub edit: Option<(i64, f64)>,
    /// clockwise, degrees
    pub rotation: u32,
}
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Sample {
    pub offset: u64,
    pub size: u32,
    pub dts: i64,
    pub pts: i64,
    pub key: bool,
}

fn boxes(mut b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut v = vec![];
    while b.len() >= 8 {
        let mut n = u32::from_be_bytes(b[..4].try_into().unwrap()) as usize;
        let k: [u8; 4] = b[4..8].try_into().unwrap();
        let mut head = 8;
        if n == 1 && b.len() >= 16 {
            n = u64::from_be_bytes(b[8..16].try_into().unwrap()) as usize;
            head = 16;
        } else if n == 0 {
            n = b.len();
        }
        if n < head || n > b.len() {
            break;
        }
        v.push((k, &b[head..n]));
        b = &b[n..];
    }
    v
}
pub fn find<'a>(b: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(b, |b, k| boxes(b).into_iter().find(|x| x.0 == **k).map(|x| x.1))
}
fn u32s(b: &[u8]) -> Vec<u32> {
    b.chunks_exact(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect()
}

/// The `moov` box of a file, or `None` when it is not an MP4.
fn moov(f: &mut File) -> std::io::Result<Option<Vec<u8>>> {
    let end = f.seek(SeekFrom::End(0))?;
    let mut pos = 0;
    let mut first = true;
    while pos + 8 <= end {
        f.seek(SeekFrom::Start(pos))?;
        let mut h = [0; 16];
        let got = f.read(&mut h)?;
        if got < 8 {
            break;
        }
        let k: [u8; 4] = h[4..8].try_into().unwrap();
        if first && ![b"ftyp", b"moov", b"wide", b"free", b"mdat", b"skip"].contains(&&k) {
            return Ok(None);
        }
        first = false;
        let (mut n, mut head) = (u32::from_be_bytes(h[..4].try_into().unwrap()) as u64, 8);
        if n == 1 && got == 16 {
            n = u64::from_be_bytes(h[8..16].try_into().unwrap());
            head = 16;
        } else if n == 0 {
            n = end - pos;
        }
        if n < head || pos.saturating_add(n) > end {
            break;
        }
        if &k == b"moov" {
            let mut v = vec![0; (n - head) as usize];
            f.seek(SeekFrom::Start(pos + head))?;
            f.read_exact(&mut v)?;
            return Ok(Some(v));
        }
        pos += n;
    }
    Ok(None)
}

/// Tracks of an MP4 or MOV file; empty when it is something else (or fragmented).
pub fn read(path: &Path) -> Result<Vec<Info>> {
    let mut f = File::open(path).map_err(|e| Error::io(path, e))?;
    let Some(m) = moov(&mut f).map_err(|e| Error::io(path, e))? else { return Ok(vec![]) };
    Ok(parse_moov(&m))
}
/// The same for a file in memory.
pub fn read_bytes(b: &[u8]) -> Vec<Info> {
    find(b, &[b"moov"]).map(parse_moov).unwrap_or_default()
}
fn parse_moov(m: &[u8]) -> Vec<Info> {
    let movie_scale = find(m, &[b"mvhd"]).and_then(|h| u32s(h).get(if h.first() == Some(&1) { 5 } else { 3 }).copied()).unwrap_or(1000).max(1);
    boxes(m).into_iter().filter(|b| &b.0 == b"trak").filter_map(|b| track(b.1, movie_scale)).collect()
}
fn track(t: &[u8], movie_scale: u32) -> Option<Info> {
    let mdia = find(t, &[b"mdia"])?;
    let mdhd = find(mdia, &[b"mdhd"])?;
    let mut i = Info { handler: find(mdia, &[b"hdlr"])?.get(8..12)?.try_into().ok()?, timescale: *u32s(mdhd).get(if mdhd.first() == Some(&1) { 5 } else { 3 })?, ..Default::default() };
    i.timescale = i.timescale.max(1);
    if let Some(h) = find(t, &[b"tkhd"]) {
        let v = u32s(h);
        let at = if h.first() == Some(&1) { 13 } else { 10 };
        if let Some(m) = v.get(at..at + 2) {
            i.rotation = match (m[0] as i32 >> 16, m[1] as i32 >> 16) {
                (0, 1) => 90,
                (-1, 0) => 180,
                (0, -1) => 270,
                _ => 0,
            };
        }
    }
    if let Some(e) = find(t, &[b"edts", b"elst"]) {
        let v = u32s(e);
        let wide = e.first() == Some(&1);
        let step = if wide { 5 } else { 3 };
        for c in v.get(2..)?.chunks_exact(step) {
            let (len, time) = if wide { ((c[0] as u64) << 32 | c[1] as u64, ((c[2] as u64) << 32 | c[3] as u64) as i64) } else { (c[0] as u64, c[1] as i32 as i64) };
            if time >= 0 {
                i.edit = Some((time, len as f64 / movie_scale as f64));
                break;
            }
        }
    }
    let stbl = find(mdia, &[b"minf", b"stbl"])?;
    let (codec, entry) = boxes(find(stbl, &[b"stsd"])?.get(8..)?).into_iter().next()?;
    i.codec = codec;
    if &i.handler == b"vide" {
        i.width = u16::from_be_bytes(entry.get(24..26)?.try_into().ok()?) as u32;
        i.height = u16::from_be_bytes(entry.get(26..28)?.try_into().ok()?) as u32;
        i.config = boxes(entry.get(78..)?).into_iter().map(|(k, b)| (k, b.to_vec())).collect();
    } else if &i.handler == b"soun" {
        i.config = boxes(entry.get(28..)?).into_iter().map(|(k, b)| (k, b.to_vec())).collect();
    }
    let table = |k: &[u8; 4]| find(stbl, &[k]).map(u32s).unwrap_or_default();
    let stsz = table(b"stsz");
    // uncompressed sound has a "sample" for each moment: nobody needs that list. 77 hours of film are enough
    let n = if stsz.get(1)? != &0 && &i.handler == b"soun" { 0 } else { (*stsz.get(2)? as usize).min(1 << 24) };
    let size = |s: usize| if stsz[1] != 0 { Some(stsz[1]) } else { stsz.get(3 + s).copied() };
    let offsets: Vec<u64> = match find(stbl, &[b"co64"]) {
        Some(b) => b.get(8..)?.chunks_exact(8).map(|c| u64::from_be_bytes(c.try_into().unwrap())).collect(),
        None => table(b"stco").into_iter().skip(2).map(u64::from).collect(),
    };
    let stsc = table(b"stsc");
    let runs: Vec<&[u32]> = stsc.get(2..)?.chunks_exact(3).collect();
    let sync = table(b"stss");
    let ctts = table(b"ctts");
    let expand = |t: &[u32]| -> Vec<u32> { t.get(2..).unwrap_or(&[]).chunks_exact(2).flat_map(|c| std::iter::repeat_n(c[1], (c[0] as usize).min(n))).take(n).collect() };
    let (deltas, shifts) = (expand(&table(b"stts")), expand(&ctts));
    let start = i.edit.map_or(0, |e| e.0);
    let (mut s, mut dts, mut r) = (0, 0i64, 0);
    for (c, off) in offsets.iter().enumerate() {
        while r + 1 < runs.len() && runs[r + 1][0] as usize <= c + 1 {
            r += 1;
        }
        let mut off = *off;
        for _ in 0..runs.get(r)?[1] {
            if s >= n {
                break;
            }
            let size = size(s)?;
            i.samples.push(Sample { offset: off, size, dts: dts - start, pts: dts + shifts.get(s).map_or(0, |v| *v as i32 as i64) - start, key: sync.is_empty() });
            off += size as u64;
            dts += deltas.get(s).copied().unwrap_or(0) as i64;
            s += 1;
        }
    }
    for k in sync.iter().skip(2) {
        if let Some(x) = i.samples.get_mut((*k as usize).wrapping_sub(1)) {
            x.key = true;
        }
    }
    Some(i)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_rates() {
        for (f, want) in [(24.0, (24000, 1000)), (23.976, (24000, 1001)), (29.97, (30000, 1001)), (59.94, (60000, 1001)), (12.5, (12500, 1000)), (25.0, (25000, 1000)), (0.0, (24000, 1000)), (f32::NAN, (24000, 1000)), (8.0, (8000, 1000))] {
            assert_eq!(rational(f), want, "{f}");
        }
    }
    #[test]
    fn structure_and_reading_back() {
        let p = std::env::temp_dir().join(format!("genga-mp4-{}.mp4", std::process::id()));
        let mut v = Track::video(640, 360, 23.976);
        v.set_codec(b"avc1", &bx(b"avcC", &[&[1, 2, 3]]));
        let a = Track::aac(&[0x11, 0x90], 48000, 2, 192_000, 1024, 5000);
        let mut w = Writer::create(&p, b"avc1", false, vec![v, a]).unwrap();
        // decoding order I0 P3 B1 B2 | P5 B4
        for (i, o) in [0u32, 3, 1, 2, 5, 4].into_iter().enumerate() {
            w.sample(0, &vec![i as u8; 10 + i], i == 0, o).unwrap();
            if i % 2 == 1 {
                w.sample(1, &[0xaa; 7], true, 0).unwrap();
                w.sample(1, &[0xbb; 9], true, 0).unwrap();
            }
        }
        w.finish().unwrap();
        let b = std::fs::read(&p).unwrap();
        let top: Vec<_> = boxes(&b).iter().map(|x| String::from_utf8_lossy(&x.0).to_string()).collect();
        assert_eq!(top, ["ftyp", "moov", "free", "mdat"], "index at the front");
        let t = read(&p).unwrap();
        std::fs::remove_file(&p).unwrap();
        assert_eq!((t.len(), &t[0].codec, &t[1].codec, t[0].width, t[0].height), (2, b"avc1", b"mp4a", 640, 360));
        // every sample is where the index says
        for (i, s) in t[0].samples.iter().enumerate() {
            assert_eq!(&b[s.offset as usize..][..s.size as usize], &vec![i as u8; 10 + i][..]);
        }
        assert_eq!(b[t[1].samples[3].offset as usize], 0xbb);
        // pictures start at 0 and are shown in order, whatever the order they are stored in
        assert_eq!(t[0].samples.iter().map(|s| s.pts / 1001).collect::<Vec<_>>(), [0, 3, 1, 2, 5, 4]);
        assert!(t[0].samples.iter().all(|s| s.pts + t[0].edit.unwrap().0 >= s.dts + t[0].edit.unwrap().0));
        assert_eq!(t[0].samples.iter().map(|s| s.key).collect::<Vec<_>>(), [true, false, false, false, false, false]);
        assert!((t[0].edit.unwrap().1 - 6.0 * 1001.0 / 24000.0).abs() < 1e-9);
        assert!(t[1].edit.unwrap().0 == 1024 && (t[1].edit.unwrap().1 - 5000.0 / 48000.0).abs() < 1e-4);
        assert_eq!(read_bytes(&b)[1].samples, t[1].samples);
        assert!(read_bytes(b"hello world, no film here").is_empty());
    }
}
