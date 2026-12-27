//! WebM files: AV1 pictures, Opus sound, index at the front.

use crate::{bitstream, mp4::rational};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

/// EBML element with a full-length size.
fn el(id: u32, body: &[u8]) -> Vec<u8> {
    let mut v = id_bytes(id);
    v.extend(size(body.len() as u64));
    v.extend(body);
    v
}
fn id_bytes(id: u32) -> Vec<u8> {
    id.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect()
}
fn size(n: u64) -> Vec<u8> {
    let len = (1..8).find(|k| n < (1u64 << (7 * k)) - 1).unwrap_or(8);
    let v = n | 1 << (7 * len);
    v.to_be_bytes()[8 - len as usize..].to_vec()
}
fn uint(id: u32, v: u64) -> Vec<u8> {
    let b = v.to_be_bytes();
    let n = b.iter().position(|b| *b != 0).unwrap_or(7);
    el(id, &b[n..])
}
fn float(id: u32, v: f64) -> Vec<u8> {
    el(id, &v.to_be_bytes())
}
fn text(id: u32, v: &str) -> Vec<u8> {
    el(id, v.as_bytes())
}

pub struct Sound {
    /// samples the decoder drops at the start
    pub skip: u16,
    /// samples to play
    pub length: u64,
}
struct Block {
    /// nanoseconds
    at: u64,
    track: u8,
    key: bool,
    /// nanoseconds to drop at the end (last sound packet)
    discard: u64,
    data: Vec<u8>,
}
pub struct Writer {
    file: std::io::BufWriter<File>,
    len: u64,
    size: (u32, u32),
    rate: (u32, u32),
    sound: Option<Sound>,
    header: Vec<u8>,
    pictures: u32,
    packets: u64,
    /// waiting to be sorted by time into a cluster
    blocks: Vec<Block>,
    /// (time in ms, offset in the payload)
    cues: Vec<(u64, u64)>,
}
const MS: u64 = 1_000_000;

impl Writer {
    pub fn create(path: &Path, size: (u32, u32), fps: f32, sound: Option<Sound>) -> std::io::Result<Writer> {
        let f = File::options().read(true).write(true).create(true).truncate(true).open(path)?;
        Ok(Writer { file: std::io::BufWriter::with_capacity(1 << 20, f), len: 0, size, rate: rational(fps), sound, header: vec![], pictures: 0, packets: 0, blocks: vec![], cues: vec![] })
    }
    /// Nanoseconds.
    pub fn time(&self, picture: u32) -> u64 {
        (picture as u128 * self.rate.1 as u128 * 1_000_000_000 / self.rate.0 as u128) as u64
    }
    /// All sound before this picture must have been handed in already.
    pub fn video(&mut self, data: &[u8], key: bool, order: u32, header: &[u8]) -> std::io::Result<()> {
        if self.header.is_empty() {
            self.header = header.to_vec();
        }
        let at = self.time(order);
        if key && self.blocks.iter().any(|b| b.track == 1) {
            // a cluster starts with a key picture; later sound moves to the next one
            self.cluster(at)?;
        }
        self.pictures = self.pictures.max(order + 1);
        self.blocks.push(Block { at, track: 1, key, discard: 0, data: data.to_vec() });
        Ok(())
    }
    pub fn sound(&mut self, data: &[u8]) {
        let at = self.packets * 20 * MS;
        self.packets += 1;
        let needed = self.sound.as_ref().map_or(0, |s| s.skip as u64 + s.length);
        let discard = (self.packets * 960).saturating_sub(needed) * 1_000_000_000 / 48000;
        self.blocks.push(Block { at, track: 2, key: true, discard, data: data.to_vec() });
    }
    /// Nanoseconds.
    pub fn sound_time(&self) -> u64 {
        self.packets * 20 * MS
    }
    /// Write everything before `end`.
    fn cluster(&mut self, end: u64) -> std::io::Result<()> {
        let (mut now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.blocks).into_iter().partition(|b| b.at < end);
        self.blocks = later;
        now.sort_by_key(|b| (b.at, b.track));
        // times inside a cluster are 16 bit milliseconds
        while let Some(first) = now.first() {
            let start = first.at / MS;
            let n = now.iter().position(|b| b.at / MS - start > 30_000).unwrap_or(now.len());
            let mut body = uint(0xE7, start);
            for b in now.drain(..n) {
                let mut s = vec![0x80 | b.track];
                s.extend((((b.at + MS / 2) / MS - start) as i16).to_be_bytes());
                s.push(if b.key && b.discard == 0 { 0x80 } else { 0 });
                s.extend(b.data);
                if b.discard == 0 {
                    body.extend(el(0xA3, &s));
                } else {
                    body.extend(el(0xA0, &[el(0xA1, &s), el(0x75A2, &(b.discard as i64).to_be_bytes())].concat()));
                }
            }
            self.cues.push((start, self.len));
            let c = el(0x1F43B675, &body);
            self.len += c.len() as u64;
            self.file.write_all(&c)?;
        }
        Ok(())
    }
    pub fn finish(mut self) -> std::io::Result<()> {
        self.cluster(u64::MAX)?;
        let picture_end = self.time(self.pictures) as f64 / 1e6;
        let sound_end = self.sound.as_ref().map_or(0.0, |s| s.length as f64 / 48.0);
        let head = el(0x1A45DFA3, &[uint(0x4286, 1), uint(0x42F7, 1), uint(0x42F2, 4), uint(0x42F3, 8), text(0x4282, "webm"), uint(0x4287, 4), uint(0x4285, 2)].concat());
        let info = el(0x1549A966, &[uint(0x2AD7B1, MS), float(0x4489, picture_end.max(sound_end)), text(0x4D80, "Genga"), text(0x5741, "Genga")].concat());
        let colour = el(0x55B0, &[uint(0x55B1, 1), uint(0x55B2, 8), uint(0x55B3, 1), uint(0x55B4, 1), uint(0x55B7, 1), uint(0x55B8, 2), uint(0x55B9, 1), uint(0x55BA, 1), uint(0x55BB, 1)].concat());
        let seq = bitstream::obus(&self.header).into_iter().find(|o| o.0 == 1).map(|o| (o.1.to_vec(), o.2.to_vec())).unwrap_or_default();
        let private = [&bitstream::av1c(&seq.1)[..], &seq.0].concat();
        let frame_ns = self.time(1);
        let video = [uint(0xD7, 1), uint(0x73C5, 1), uint(0x83, 1), uint(0x9C, 0), text(0x86, "V_AV1"), el(0x63A2, &private), uint(0x23E383, frame_ns), el(0xE0, &[uint(0xB0, self.size.0 as u64), uint(0xBA, self.size.1 as u64), uint(0x9A, 2), colour].concat())].concat();
        let mut tracks = el(0xAE, &video);
        if let Some(s) = &self.sound {
            let mut opus = b"OpusHead\x01\x02".to_vec();
            opus.extend(s.skip.to_le_bytes());
            opus.extend(48000u32.to_le_bytes());
            opus.extend([0, 0, 0]);
            let audio = [uint(0xD7, 2), uint(0x73C5, 2), uint(0x83, 2), uint(0x9C, 0), text(0x86, "A_OPUS"), el(0x63A2, &opus), uint(0x56AA, s.skip as u64 * 1_000_000_000 / 48000), uint(0x56BB, 80 * MS), el(0xE1, &[float(0xB5, 48000.0), uint(0x9F, 2)].concat())].concat();
            tracks.extend(el(0xAE, &audio));
        }
        let tracks = el(0x1654AE6B, &tracks);
        // cues point past themselves: fixed-size numbers keep their own length constant
        let cues = |base: u64| {
            let points: Vec<u8> = self.cues.iter().flat_map(|(t, o)| el(0xBB, &[uint(0xB3, *t), el(0xB7, &[uint(0xF7, 1), el(0xF1, &(base + o).to_be_bytes())].concat())].concat())).collect();
            el(0x1C53BB6B, &points)
        };
        let base = (info.len() + tracks.len() + cues(0).len()) as u64;
        let body = [info, tracks, cues(base)].concat();
        let mut front = head;
        front.extend(id_bytes(0x18538067));
        front.extend((1u64 << 56 | (body.len() as u64 + self.len)).to_be_bytes());
        front.extend(body);

        self.file.flush()?;
        let mut f = self.file.into_inner().map_err(|e| e.into_error())?;
        shift(&mut f, 0, self.len, front.len() as u64)?;
        f.seek(SeekFrom::Start(0))?;
        f.write_all(&front)?;
        f.flush()
    }
}

/// Nanoseconds of sound to drop at the end of a file (the last `DiscardPadding`).
pub fn discard(file: &[u8]) -> u64 {
    fn number(b: &[u8], at: &mut usize, marker: bool) -> Option<u64> {
        let first = *b.get(*at)?;
        let n = first.leading_zeros() as usize + 1;
        let mut v = b.get(*at..*at + n.min(8))?.iter().fold(0u64, |v, b| v << 8 | *b as u64);
        *at += n;
        if !marker {
            v &= !(1 << (7 * n));
            if v == (1 << (7 * n)) - 1 {
                return Some(u64::MAX); // unknown: to the end
            }
        }
        Some(v)
    }
    let (mut at, mut last) = (0, 0);
    while let (Some(id), Some(n)) = (number(file, &mut at, true), number(file, &mut at, false)) {
        // segment, cluster, block group: look inside
        if matches!(id, 0x18538067 | 0x1F43B675 | 0xA0) {
            continue;
        }
        let end = at.saturating_add(n as usize);
        if id == 0x75A2 {
            last = file.get(at..end).map_or(0, |b| b.iter().fold(0, |v, b| v << 8 | *b as u64));
        }
        at = end;
    }
    last
}

/// Move the bytes `start..end` of a file back by `by`, last part first.
pub fn shift(f: &mut File, start: u64, mut end: u64, by: u64) -> std::io::Result<()> {
    let mut buf = vec![0; (1u64 << 23).min(end - start) as usize];
    while end > start {
        let n = (buf.len() as u64).min(end - start);
        f.seek(SeekFrom::Start(end - n))?;
        f.read_exact(&mut buf[..n as usize])?;
        f.seek(SeekFrom::Start(end - n + by))?;
        f.write_all(&buf[..n as usize])?;
        end -= n;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizes() {
        assert_eq!(size(5), [0x85]);
        assert_eq!(size(126), [0xfe]);
        assert_eq!(size(127), [0x40, 127]); // 0xff would mean "unknown"
        assert_eq!(size(500), [0x41, 0xf4]);
        assert_eq!(uint(0xE7, 0), [0xE7, 0x81, 0]);
        assert_eq!(uint(0x2AD7B1, 1_000_000), [0x2A, 0xD7, 0xB1, 0x83, 0x0F, 0x42, 0x40]);
        let group = |ns: u64| el(0xA0, &[el(0xA1, &[1, 2, 3]), el(0x75A2, &ns.to_be_bytes())].concat());
        let file = [el(0x1A45DFA3, &[7; 200]), el(0x18538067, &[el(0x1F43B675, &group(5)), el(0x1F43B675, &group(1_234_567))].concat())].concat();
        assert_eq!(discard(&file), 1_234_567);
        assert_eq!(discard(&file[..40]), 0);
    }
}
