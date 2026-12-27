//! Sound in memory: loading, resampling, saving.

use genga_core::{Error, Result};
use rayon::prelude::*;
use std::path::Path;

/// Stereo sound, -1..1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audio {
    pub rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Audio {
    /// WAV, MP3, OGG, FLAC, M4A, Opus, AIFF, or the sound of a video file.
    pub fn load(path: impl AsRef<Path>) -> Result<Audio> {
        let path = path.as_ref();
        match Self::of_film(path)? {
            Some(a) => Ok(a),
            None => Err(Error::io(path, "there is no sound in this file")),
        }
    }
    /// The same, but a film without sound is not an error.
    pub fn of_film(path: &Path) -> Result<Option<Audio>> {
        let io = |e| Error::io(path, e);
        let big = std::fs::metadata(path).map_err(io)?.len() > 512 << 20;
        let r = if big {
            let tracks = crate::mp4::read(path).unwrap_or_default();
            let f = std::fs::File::open(path).map_err(io)?;
            guarded(|| decode_any(Box::new(f), tracks, 0))
        } else {
            Self::decode(&std::fs::read(path).map_err(io)?)
        };
        match r {
            Ok(a) => Ok(Some(a)),
            Err(e) => match with_ffmpeg(path) {
                Some(a) => Ok(a),
                // a film Genga shows but whose sound it cannot find
                None if e.to_string().contains(NO_TRACK) => Ok(None),
                None => Err(Error::io(path, e)),
            },
        }
    }
    /// The same from a file in memory.
    pub fn decode(bytes: &[u8]) -> Result<Audio> {
        if bytes.is_empty() {
            return Err(Error::invalid("the sound file is empty"));
        }
        if bytes.starts_with(b"OggS") && bytes.get(28..36) == Some(b"OpusHead") {
            return guarded(|| decode_opus(bytes));
        }
        guarded(|| decode_any(Box::new(std::io::Cursor::new(bytes.to_vec())), crate::mp4::read_bytes(bytes), crate::webm::discard(bytes)))
    }
    pub fn seconds(&self) -> f32 {
        self.left.len() as f32 / self.rate.max(1) as f32
    }
    /// 16-bit WAV.
    pub fn save_wav(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        std::fs::write(path, self.to_wav()).map_err(|e| Error::io(path, e))
    }
    /// By extension: .wav (16 bit) or .m4a (AAC, 192 kbit/s).
    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))?;
        }
        match path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
            Some("wav") => self.save_wav(path),
            Some("m4a") => crate::sound_out::m4a(self, path),
            _ => Err(Error::invalid(format!("{}: sound can be saved as .wav or .m4a", path.display()))),
        }
    }
    /// An .m4a file in memory: a tenth of the size of a WAV file.
    pub fn to_m4a(&self) -> Result<Vec<u8>> {
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let tmp = std::env::temp_dir().join(format!("genga-{}-{}.m4a", std::process::id(), COUNT.fetch_add(1, Relaxed)));
        let r = crate::sound_out::m4a(self, &tmp).and_then(|_| std::fs::read(&tmp).map_err(|e| Error::io(&tmp, e)));
        std::fs::remove_file(&tmp).ok();
        r
    }
    /// A 16-bit WAV file in memory, dithered.
    pub fn to_wav(&self) -> Vec<u8> {
        let n = self.left.len() * 4;
        let mut v = Vec::with_capacity(44 + n);
        v.extend(b"RIFF");
        v.extend(((36 + n as u64).min(u32::MAX as u64) as u32).to_le_bytes());
        v.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        v.extend(self.rate.to_le_bytes());
        v.extend((self.rate * 4).to_le_bytes());
        v.extend(b"\x04\0\x10\0data");
        v.extend((n.min(u32::MAX as usize) as u32).to_le_bytes());
        let mut rng = genga_core::Rng::new(1);
        for (l, r) in self.left.iter().zip(&self.right) {
            for s in [l, r] {
                // silence stays silent
                let d = if *s == 0.0 { 0.0 } else { rng.f32() - rng.f32() };
                v.extend(((s * 32767.0 + d).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
            }
        }
        v
    }
    pub fn silence(rate: u32, samples: usize) -> Audio {
        Audio { rate, left: vec![0.0; samples], right: vec![0.0; samples] }
    }
    pub fn resampled(&self, rate: u32) -> Audio {
        if rate == self.rate || self.rate == 0 {
            return Audio { rate, ..self.clone() };
        }
        let speed = self.rate as f64 / rate as f64;
        let n = (self.left.len() as f64 / speed).round() as usize;
        let k = Kernel::new(speed);
        Audio { rate, left: k.run(&self.left, 0.0, speed, n, false), right: k.run(&self.right, 0.0, speed, n, false) }
    }
}

/// Windowed-sinc interpolation at any speed; no delay, about 100 dB clean.
pub struct Kernel {
    /// taps per side
    half: usize,
    /// `PHASES + 1` rows of `2 * half`
    table: Vec<f32>,
}
const PHASES: usize = 1024;
impl Kernel {
    /// `speed`: source samples per output sample.
    pub fn new(speed: f64) -> Kernel {
        let stretch = speed.max(1.0);
        let half = (48.0 * stretch).ceil().min(4096.0) as usize;
        let cut = 0.957 / stretch;
        let bessel = |x: f64| {
            let (mut sum, mut t) = (1.0, 1.0);
            for k in 1..40 {
                t *= (x / 2.0 / k as f64).powi(2);
                sum += t;
            }
            sum
        };
        const BETA: f64 = 10.0;
        let norm = bessel(BETA);
        let table = (0..=PHASES)
            .into_par_iter()
            .flat_map_iter(|p| {
                let frac = p as f64 / PHASES as f64;
                let row: Vec<f64> = (0..2 * half)
                    .map(|i| {
                        let x = i as f64 - (half as f64 - 1.0) - frac;
                        let u = x / half as f64;
                        if u.abs() >= 1.0 {
                            return 0.0;
                        }
                        let a = std::f64::consts::PI * x * cut;
                        let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                        sinc * bessel(BETA * (1.0 - u * u).sqrt()) / norm
                    })
                    .collect();
                let sum: f64 = row.iter().sum(); // exactly 1 at 0 Hz
                row.into_iter().map(move |v| (v / sum) as f32)
            })
            .collect();
        Kernel { half, table }
    }
    /// `n` samples from position `start`, `speed` apart. Outside the source is silence, or the
    /// source again when `wrap`.
    pub fn run(&self, src: &[f32], start: f64, speed: f64, n: usize, wrap: bool) -> Vec<f32> {
        let (len, taps) = (src.len() as i64, 2 * self.half);
        if len == 0 {
            return vec![0.0; n];
        }
        let block = |k: usize, out: &mut [f32]| {
            let mut edge = vec![0.0; taps];
            for (i, o) in out.iter_mut().enumerate() {
                let at = start + (k * 4096 + i) as f64 * speed;
                let whole = at.floor();
                let phase = (at - whole) * PHASES as f64;
                let (p, t) = (phase as usize, phase.fract() as f32);
                let first = whole as i64 - (self.half as i64 - 1);
                let s = if first >= 0 && first + taps as i64 <= len {
                    &src[first as usize..][..taps]
                } else {
                    if !wrap && (first >= len || first + (taps as i64) < 0) {
                        *o = 0.0;
                        continue;
                    }
                    for (j, e) in edge.iter_mut().enumerate() {
                        let q = first + j as i64;
                        *e = if wrap { src[q.rem_euclid(len) as usize] } else if (0..len).contains(&q) { src[q as usize] } else { 0.0 };
                    }
                    &edge
                };
                let row = |p: usize| dot(s, &self.table[p * taps..][..taps]);
                let a = row(p);
                *o = if t == 0.0 { a } else { a + (row(p + 1) - a) * t };
            }
        };
        let mut out = vec![0.0; n];
        out.par_chunks_mut(4096).enumerate().for_each(|(k, o)| block(k, o));
        out
    }
}
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sum = [0f32; 8];
    for (a, b) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            sum[i] += a[i] * b[i];
        }
    }
    sum.iter().sum::<f32>() + a.chunks_exact(8).remainder().iter().zip(b.chunks_exact(8).remainder()).map(|(a, b)| a * b).sum::<f32>()
}

/// The readers of other people panic on some damaged files.
pub(crate) fn guarded<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err(Error::invalid("the file is damaged")))
}
const NO_TRACK: &str = "this file has no sound track";
/// What Genga cannot read itself, through an installed `ffmpeg`. `Some(None)`: a film without sound.
fn with_ffmpeg(path: &Path) -> Option<Option<Audio>> {
    let out = std::process::Command::new(crate::ffmpeg_program()?).args(["-v", "error", "-i"]).arg(path).args(["-map", "0:a:0?", "-map", "0:v:0?", "-vn", "-f", "f32le", "-ac", "2", "-ar", "48000", "-"]).stdin(std::process::Stdio::null()).output().ok()?;
    if out.stdout.is_empty() {
        return String::from_utf8_lossy(&out.stderr).contains("does not contain any stream").then_some(None);
    }
    let v: Vec<f32> = out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let mut a = Audio { rate: 48000, ..Default::default() };
    interleaved(&v, 2, &mut a);
    ready(a).ok().map(Some)
}
/// `tracks`: what the index says when it is an MP4 file; `drop_end`: nanoseconds, WebM only.
fn decode_any(source: Box<dyn symphonia::core::io::MediaSource>, tracks: Vec<crate::mp4::Info>, drop_end: u64) -> Result<Audio> {
    use symphonia::core::{codecs::audio::well_known::CODEC_ID_OPUS, errors::Error as E, formats::TrackType, io::MediaSourceStream};
    let bad = |e: E| Error::invalid(format!("not a sound file Genga can read ({e}); use WAV, MP3, OGG, FLAC, M4A or Opus"));
    let source = MediaSourceStream::new(source, Default::default());
    let mut format = symphonia::default::get_probe().probe(&Default::default(), source, Default::default(), Default::default()).map_err(bad)?;
    let track = format.default_track(TrackType::Audio).ok_or_else(|| Error::invalid(NO_TRACK))?;
    let id = track.id;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or_else(|| Error::invalid("this file has no sound track Genga can read"))?.clone();
    let mut out = Audio { rate: params.sample_rate.unwrap_or(48000), ..Default::default() };
    let mut planes: Vec<Vec<f32>> = vec![];
    if params.codec == CODEC_ID_OPUS {
        // WebM and Matroska
        let head = params.extra_data.as_deref().unwrap_or(&[]);
        let channels = head.get(9).copied().unwrap_or(2).clamp(1, 2) as usize;
        let skip = head.get(10..12).map_or(312, |b| u16::from_le_bytes([b[0], b[1]])) as usize;
        let mut d = opus_pure::OpusDecoder::new(48000, channels).map_err(|e| Error::invalid(e.to_string()))?;
        let mut buf = vec![0f32; opus_pure::MAX_PACKET_SAMPLES * channels];
        while let Ok(Some(p)) = format.next_packet() {
            if p.track_id == id {
                if let Ok(n) = d.decode(&p.data, opus_pure::MAX_PACKET_SAMPLES, &mut buf) {
                    interleaved(&buf[..n * channels], channels, &mut out);
                }
            }
        }
        out.rate = 48000;
        let end = (drop_end as f64 * 48e-6).round() as usize;
        let n = out.left.len().saturating_sub(skip + end);
        cut(&mut out, skip, n);
        return ready(out);
    }
    let mut decoder = symphonia::default::get_codecs().make_audio_decoder(&params, &Default::default()).map_err(bad)?;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            // a file that breaks off still gives what it has
            Err(e) if out.left.is_empty() => return Err(bad(e)),
            Err(_) => break,
        };
        if packet.track_id != id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                out.rate = buf.spec().rate();
                planes.clear();
                buf.copy_to_vecs_planar(&mut planes);
                down_mix(&planes, &mut out);
            }
            Err(E::DecodeError(_) | E::IoError(_)) => {}
            Err(e) => return Err(bad(e)),
        }
    }
    // MP4 says which part of the decoded sound counts
    if let Some(t) = tracks.into_iter().find(|t| &t.handler == b"soun") {
        if let Some((from, seconds)) = t.edit {
            let k = out.rate as f64 / t.timescale as f64;
            let n = if seconds > 0.0 { (seconds * out.rate as f64).round() as usize } else { usize::MAX };
            cut(&mut out, (from as f64 * k).round() as usize, n);
        }
    }
    ready(out)
}
fn decode_opus(bytes: &[u8]) -> Result<Audio> {
    let bad = |e: opus_pure::Error| Error::invalid(format!("damaged Opus file: {e}"));
    let mut r = opus_pure::OggOpusReader::new(bytes).map_err(bad)?;
    let head = r.head().clone();
    let channels = head.channel_count as usize;
    let mut d = head.decoder(48000).map_err(bad)?;
    let mut trim = opus_pure::Trim::new(&head, 48000, channels).map_err(bad)?;
    let mut buf = vec![0f32; opus_pure::MAX_PACKET_SAMPLES * channels];
    let mut out = Audio { rate: 48000, ..Default::default() };
    for p in r.packets() {
        let Ok(p) = p else { break };
        if let Ok(n) = d.decode(&p.data, opus_pure::MAX_PACKET_SAMPLES, &mut buf) {
            interleaved(trim.keep(&p, &buf[..n * channels]), channels, &mut out);
        }
    }
    ready(out)
}
fn interleaved(s: &[f32], channels: usize, out: &mut Audio) {
    out.left.extend(s.iter().step_by(channels));
    out.right.extend(s.iter().skip(channels - 1).step_by(channels));
}
/// Any number of channels (in WAV order: front left, right, centre, bass, sides...) to two.
fn down_mix(p: &[Vec<f32>], out: &mut Audio) {
    let (at, n) = (out.left.len(), p.first().map_or(0, |c| c.len()));
    match p {
        [] => {}
        [m] => {
            out.left.extend(m);
            out.right.extend(m);
        }
        [l, r] => {
            out.left.extend(l);
            out.right.extend(r);
        }
        _ => {
            out.left.resize(at + n, 0.0);
            out.right.resize(at + n, 0.0);
            const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
            // 3: L R C, 4: L R + sides, 5: L R C + sides, 6 and more: L R C LFE + sides
            let gain = |i: usize| match (p.len(), i) {
                (_, 0) => (1.0, 0.0),
                (_, 1) => (0.0, 1.0),
                (4, 2) => (H, 0.0),
                (4, 3) => (0.0, H),
                (_, 2) => (H, H),
                (5, 3) => (H, 0.0),
                (5, 4) => (0.0, H),
                (_, 3) => (0.0, 0.0),
                (_, i) if i % 2 == 0 => (H, 0.0),
                _ => (0.0, H),
            };
            for (i, c) in p.iter().enumerate() {
                let (l, r) = gain(i);
                c.iter().enumerate().for_each(|(k, v)| {
                    out.left[at + k] += v * l * 0.6;
                    out.right[at + k] += v * r * 0.6;
                });
            }
        }
    }
}
fn cut(a: &mut Audio, skip: usize, n: usize) {
    for c in [&mut a.left, &mut a.right] {
        c.drain(..skip.min(c.len()));
        c.truncate(n);
    }
}
fn ready(mut a: Audio) -> Result<Audio> {
    if a.left.is_empty() {
        return Err(Error::invalid("there is no sound in this file"));
    }
    a.right.resize(a.left.len(), 0.0);
    a.left.iter_mut().chain(&mut a.right).filter(|v| !v.is_finite()).for_each(|v| *v = 0.0);
    Ok(a)
}
