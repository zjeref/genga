//! Sound encoders. Both run in a thread of their own while the pictures are encoded.

use crate::{Audio, mp4, webm};
use genga_core::{Error, Result};
use std::sync::{Arc, mpsc};

type Packets = mpsc::Receiver<Vec<Vec<u8>>>;
const AAC_RATE: u32 = 192_000;
const OPUS_RATE: i32 = 160_000;

/// AAC-LC, 192 kbit/s, for MP4.
pub fn aac(a: Arc<Audio>) -> Result<(mp4::Track, Packets)> {
    use chelys_aac::{Config, Encoder, Framing, Rate};
    let c = Config::new(a.rate, 2, Rate::Constant { bits_per_second: AAC_RATE }).framing(Framing::Raw);
    let mut e = Encoder::new(c).map_err(|e| Error::invalid(format!("sound at {} Hz cannot be written: {e}", a.rate)))?;
    let track = mp4::Track::aac(&e.audio_specific_config(), a.rate, 2, AAC_RATE, e.delay() as u32, a.left.len() as u64);
    let (tx, rx) = mpsc::sync_channel(64);
    std::thread::spawn(move || {
        let mut out: Vec<Vec<u8>> = vec![];
        for (l, r) in a.left.chunks(16384).zip(a.right.chunks(16384)) {
            if e.encode_planar(&[l, r], &mut |p: &[u8]| out.push(p.to_vec())).is_err() || tx.send(std::mem::take(&mut out)).is_err() {
                return; // the film was cancelled
            }
        }
        e.finish(&mut |p: &[u8]| out.push(p.to_vec()));
        tx.send(out).ok();
    });
    Ok((track, rx))
}

/// A sound file without pictures.
pub fn m4a(a: &Audio, path: &std::path::Path) -> Result<()> {
    if a.left.is_empty() {
        return Err(Error::invalid("there is no sound to save"));
    }
    let (track, packets) = aac(Arc::new(a.clone()))?;
    let io = |e| Error::io(path, e);
    let mut w = mp4::Writer::create(path, b"M4A ", false, vec![track]).map_err(io)?;
    for p in packets.iter().flatten() {
        w.sample(0, &p, true, 0).map_err(io)?;
    }
    w.finish().map_err(io)
}

/// Opus, 160 kbit/s, for WebM. Always 48 kHz.
pub fn opus(a: Arc<Audio>) -> (webm::Sound, Packets) {
    use opus_pure::{Application, MAX_PACKET_BYTES, OpusEncoder};
    let a = if a.rate == 48000 { a } else { Arc::new(a.resampled(48000)) };
    let mut e = OpusEncoder::new(48000, 2, Application::Audio).expect("48 kHz stereo is always possible");
    e.bitrate_bps = OPUS_RATE;
    let skip = e.lookahead() as u16;
    let track = webm::Sound { skip, length: a.left.len() as u64 };
    let (tx, rx) = mpsc::sync_channel(64);
    std::thread::spawn(move || {
        const N: usize = 960;
        let total = (a.left.len() + skip as usize).div_ceil(N);
        let mut buf = vec![0u8; MAX_PACKET_BYTES];
        let mut out = vec![];
        for k in 0..total {
            let at = |v: &[f32], i: usize| v.get(k * N + i).copied().unwrap_or(0.0);
            let pcm: Vec<f32> = (0..N).flat_map(|i| [at(&a.left, i), at(&a.right, i)]).collect();
            let Ok(n) = e.encode(&pcm, N, &mut buf) else { return };
            out.push(buf[..n].to_vec());
            if (out.len() == 16 || k + 1 == total) && tx.send(std::mem::take(&mut out)).is_err() {
                return;
            }
        }
    });
    (track, rx)
}
