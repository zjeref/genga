//! The H.264 decoder on the processor, for computers without an NVIDIA card and films too small for
//! one. It is used like [`crate::nvdec::Nvdec`].

use crate::nvdec::Raw;
use rusty_h264_decoder::Decoder;
use std::collections::BTreeMap;

pub struct SoftH264 {
    dec: Decoder,
    /// decoded pictures by the time they are shown
    out: BTreeMap<i64, Raw>,
    from: i64,
    ended: bool,
    full: bool,
    /// `None`: guessed by size
    m601: Option<bool>,
}
impl SoftH264 {
    /// `colr`: the box of that name in the film file, if there is one
    pub fn new(colr: Option<&[u8]>) -> SoftH264 {
        let c = colr.filter(|c| c.starts_with(b"nclx") || c.starts_with(b"nclc"));
        let m601 = c.and_then(|c| match u16::from_be_bytes([*c.get(8)?, *c.get(9)?]) {
            4..=6 => Some(true),
            1 | 9 | 10 => Some(false),
            _ => None,
        });
        SoftH264 { dec: Decoder::new(), out: BTreeMap::new(), from: i64::MIN, ended: false, full: c.and_then(|c| c.get(10)).is_some_and(|b| b & 128 != 0), m601 }
    }
    pub fn restart(&mut self, from: i64) {
        self.dec = Decoder::new();
        self.out.clear();
        self.ended = false;
        self.skip_to(from);
    }
    pub fn skip_to(&mut self, from: i64) {
        self.from = from;
        self.out = self.out.split_off(&from);
    }
    pub fn feed(&mut self, packet: Option<(&[u8], i64)>) -> Result<(), String> {
        let Some((data, time)) = packet else {
            self.ended = true;
            return Ok(());
        };
        let f = self.dec.decode(data).map_err(|e| format!("the built-in H.264 decoder cannot read this film ({e:?})"))?;
        if let Some(f) = f {
            if time >= self.from {
                let uv = f.u.iter().zip(&f.v).flat_map(|(u, v)| [*u, *v]).collect();
                self.out.insert(time, Raw::new(time, (f.width, f.height), (f.y, uv), self.full, self.m601.unwrap_or(f.height < 720)));
            } else {
                self.dec.recycle_frame(f);
            }
        }
        Ok(())
    }
    /// Pictures come in decoding order. The one that is wanted goes out when it is there, a later one
    /// only when nothing earlier can follow.
    pub fn picture(&mut self) -> Option<Raw> {
        let first = *self.out.first_key_value()?.0;
        (first == self.from || self.ended || self.out.len() > 16).then(|| self.out.pop_first().map(|p| p.1))?
    }
}
