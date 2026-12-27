//! Picks a video encoder: the graphics card, else an installed `ffmpeg`, else the built-in ones.

use crate::{Codec, Encoder, Packet, VideoOptions, bitstream, color, mp4, nvenc::Nvenc};
use image::RgbaImage;
use genga_core::{Error, Result};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::OnceLock,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Backend {
    Nvenc,
    Ffmpeg,
    BuiltIn,
}

/// The encoder and its name for people. `GENGA_VIDEO_ENCODER` = `nvenc`, `ffmpeg` or `builtin` forces
/// one.
pub fn open(codec: Codec, size: (u32, u32), o: &VideoOptions, part: &Path, notes: &mut Vec<String>) -> Result<(Box<dyn Encoder>, String)> {
    let forced = std::env::var("GENGA_VIDEO_ENCODER").ok().and_then(|v| match &*v.to_lowercase() {
        "nvenc" => Some(Backend::Nvenc),
        "ffmpeg" => Some(Backend::Ffmpeg),
        "builtin" => Some(Backend::BuiltIn),
        _ => None,
    });
    match forced {
        Some(b) => open_one(b, codec, size, o, part).map_err(Error::other),
        None => {
            let mut why = vec![];
            for b in [Backend::Nvenc, Backend::Ffmpeg, Backend::BuiltIn] {
                match open_one(b, codec, size, o, part) {
                    Ok(r) => {
                        // small films are quick anywhere
                        if b != Backend::Nvenc && size.0 * size.1 > 100_000 {
                            notes.push(format!("encoding on the processor, which is slower ({})", why.join("; ")));
                        }
                        return Ok(r);
                    }
                    Err(e) => why.push(e),
                }
            }
            Err(Error::unsupported(format!("no {} encoder on this machine: {}. Use codec \"h264\"", codec.label(), why.join("; "))))
        }
    }
}
pub fn open_one(b: Backend, codec: Codec, (w, h): (u32, u32), o: &VideoOptions, part: &Path) -> std::result::Result<(Box<dyn Encoder>, String), String> {
    let rate = mp4::rational(o.fps);
    let quality = o.quality.min(51);
    Ok(match b {
        Backend::Nvenc => (Box::new(Nvenc::new(codec, w, h, rate, quality)?), format!("{} on the graphics card (NVENC)", codec.label())),
        Backend::Ffmpeg => {
            let e = Pipe::new(codec, w, h, rate, quality, part)?;
            let name = format!("{} with ffmpeg ({})", codec.label(), e.name);
            (Box::new(e), name)
        }
        Backend::BuiltIn => match codec {
            Codec::H264 => (Box::new(SoftH264::new(w, h, rate, quality)?), "H.264 on the processor (rusty_h264)".into()),
            Codec::Av1 => (Box::new(SoftAv1::new(w, h, rate, quality)?), "AV1 on the processor (rav1e)".into()),
            Codec::Hevc => return Err("there is no built-in HEVC encoder".into()),
        },
    })
}

/// An installed `ffmpeg`: `GENGA_FFMPEG`, or found on the PATH.
pub fn ffmpeg_program() -> Option<&'static Path> {
    static P: OnceLock<Option<PathBuf>> = OnceLock::new();
    P.get_or_init(|| {
        let works = |p: &Path| Command::new(p).arg("-version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
        std::env::var_os("GENGA_FFMPEG").map(PathBuf::from).into_iter().chain([PathBuf::from("ffmpeg")]).find(|p| works(p))
    })
    .as_deref()
}

/// Hands the pictures to `ffmpeg`, which writes a film without sound; that one is taken apart again
/// so that index, sound and edit lists are ours.
struct Pipe {
    child: Child,
    file: PathBuf,
    codec: Codec,
    name: &'static str,
}
impl Pipe {
    fn new(codec: Codec, w: u32, h: u32, (num, den): (u32, u32), quality: u32, part: &Path) -> std::result::Result<Pipe, String> {
        let program = ffmpeg_program().ok_or("no ffmpeg program installed")?;
        static LIST: OnceLock<String> = OnceLock::new();
        let list = LIST.get_or_init(|| Command::new(program).args(["-hide_banner", "-encoders"]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default());
        let q = quality.to_string();
        // AV1 counts to 63
        let q63 = (quality * 63 / 51).to_string();
        let choices: &[(&str, Vec<&str>)] = &match codec {
            Codec::H264 => vec![("libx264", vec!["-preset", "medium", "-crf", &q]), ("libopenh264", vec!["-b:v", "20M"])],
            Codec::Hevc => vec![("libx265", vec!["-preset", "medium", "-crf", &q, "-x265-params", "log-level=error"])],
            Codec::Av1 => vec![("libsvtav1", vec!["-preset", "7", "-crf", &q63]), ("libaom-av1", vec!["-cpu-used", "6", "-crf", &q63, "-row-mt", "1"])],
        };
        let (name, args) = choices.iter().find(|c| list.contains(c.0)).ok_or(format!("this ffmpeg has no {} encoder", codec.label()))?;
        let file = part.with_extension("part-video.mp4");
        let child = Command::new(program)
            .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "yuv420p", "-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-s"])
            .arg(format!("{w}x{h}"))
            .args(["-framerate", &format!("{num}/{den}"), "-i", "-", "-an", "-c:v", name])
            .args(args)
            .args(["-g", &(num * 2 / den).max(1).to_string(), "-pix_fmt", "yuv420p", "-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-f", "mp4"])
            .arg(&file)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("ffmpeg did not start: {e}"))?;
        let name = ["libx264", "libopenh264", "libx265", "libsvtav1", "libaom-av1"].into_iter().find(|n| n == name).unwrap_or("ffmpeg");
        Ok(Pipe { child, file, codec, name })
    }
    fn complaint(&mut self) -> String {
        self.child.stdin.take();
        let mut s = String::new();
        if let Some(e) = &mut self.child.stderr {
            e.read_to_string(&mut s).ok();
        }
        self.child.wait().ok();
        format!("ffmpeg stopped: {}", s.trim())
    }
}
impl Encoder for Pipe {
    fn encode(&mut self, picture: &RgbaImage, _: &mut Vec<Packet>) -> std::result::Result<(), String> {
        let ok = self.child.stdin.as_mut().is_some_and(|i| i.write_all(&color::to_i420(picture)).is_ok());
        if ok { Ok(()) } else { Err(self.complaint()) }
    }
    fn finish(&mut self, out: &mut Vec<Packet>) -> std::result::Result<(), String> {
        self.child.stdin.take();
        if !self.child.wait().is_ok_and(|s| s.success()) {
            return Err(self.complaint());
        }
        let b = std::fs::read(&self.file).map_err(|e| format!("ffmpeg wrote no film: {e}"))?;
        let t = mp4::read_bytes(&b).into_iter().next().ok_or("ffmpeg wrote no film")?;
        let mut header = bitstream::parameter_sets(self.codec, &t.config);
        let times: std::collections::BTreeMap<i64, u32> = {
            let mut v: Vec<i64> = t.samples.iter().map(|s| s.pts).collect();
            v.sort();
            v.into_iter().zip(0..).collect()
        };
        for s in &t.samples {
            let mut d = b.get(s.offset as usize..s.offset as usize + s.size as usize).ok_or("ffmpeg's film is damaged")?.to_vec();
            if self.codec != Codec::Av1 {
                d = bitstream::annex_b(&d, 4);
            }
            header.append(&mut d);
            out.push(Packet { data: std::mem::take(&mut header), key: s.key, order: times[&s.pts] });
        }
        Ok(())
    }
}
impl Drop for Pipe {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
        std::fs::remove_file(&self.file).ok();
    }
}
/// Groups of pictures are independent, so several are encoded at once.
struct SoftH264 {
    enc: rusty_h264_encoder::Encoder,
    frames: Vec<rusty_h264_common::YuvFrame>,
    batch: usize,
    count: u32,
}
impl SoftH264 {
    fn new(w: u32, h: u32, (num, den): (u32, u32), quality: u32) -> std::result::Result<SoftH264, String> {
        let mut c = rusty_h264_encoder::EncoderConfig::new(w as usize, h as usize);
        c.preset = rusty_h264_encoder::Preset::Balanced;
        c.qp = quality as u8;
        c.framerate = num as f32 / den as f32;
        c.gop_size = (num / den).clamp(1, 60);
        // at most 400 MB of waiting pictures
        let fit = 400_000_000 / (w as usize * h as usize * 3 / 2) / c.gop_size as usize;
        let batch = c.gop_size as usize * fit.clamp(1, rayon::current_num_threads());
        Ok(SoftH264 { enc: rusty_h264_encoder::Encoder::new(c).map_err(|e| format!("{e:?}"))?, frames: vec![], batch, count: 0 })
    }
    fn run(&mut self, out: &mut Vec<Packet>) -> std::result::Result<(), String> {
        for data in self.enc.encode_all(&self.frames).map_err(|e| format!("{e:?}"))? {
            let data = tag_bt709(&data);
            // an IDR slice is NAL type 5
            let key = data.windows(4).any(|n| n[..3] == [0, 0, 1] && n[3] & 31 == 5);
            out.push(Packet { data, key, order: self.count });
            self.count += 1;
        }
        self.frames.clear();
        Ok(())
    }
}
impl Encoder for SoftH264 {
    fn encode(&mut self, p: &RgbaImage, out: &mut Vec<Packet>) -> std::result::Result<(), String> {
        let (w, h) = (p.width() as usize, p.height() as usize);
        let i = color::to_i420(p);
        self.frames.push(rusty_h264_common::YuvFrame { width: w, height: h, y: i[..w * h].to_vec(), u: i[w * h..w * h * 5 / 4].to_vec(), v: i[w * h * 5 / 4..].to_vec() });
        if self.frames.len() < self.batch { Ok(()) } else { self.run(out) }
    }
    fn finish(&mut self, out: &mut Vec<Packet>) -> std::result::Result<(), String> {
        self.run(out)
    }
}
/// The encoder writes no colour description. Adds one to the SPS at the start of a packet: its last
/// bits are "no VUI" (0), the stop bit (1) and zeros.
fn tag_bt709(data: &[u8]) -> Vec<u8> {
    let Some(at) = data.windows(4).position(|n| n[..3] == [0, 0, 1] && n[3] & 31 == 7).map(|p| p + 3) else { return data.to_vec() };
    let end = data[at..].windows(3).position(|n| n == [0, 0, 1] || n == [0, 0, 0]).map_or(data.len(), |e| at + e);
    let sps = &data[at..end];
    let last = sps.len() - 1;
    let mut bits: Vec<bool> = sps.iter().flat_map(|b| (0..8).rev().map(move |k| b >> k & 1 == 1)).collect();
    bits.truncate((last + 1) * 8 - sps[last].trailing_zeros() as usize - 2);
    let mut put = |v: u32, n: u32| (0..n).rev().for_each(|k| bits.push(v >> k & 1 == 1));
    put(1, 1); // VUI follows
    put(0, 2); // aspect ratio, overscan
    put(1, 1); // signal type: unspecified format, limited range, BT.709 three times
    put(5, 3);
    put(0, 1);
    put(1, 1);
    put(0x01_01_01, 24);
    put(0, 6); // chroma place, timing, HRD twice, picture structure, restrictions
    put(1, 1);
    let mut out = data[..at].to_vec();
    let (mut zeros, mut new) = (0, vec![]);
    for b in bits.chunks(8) {
        let b = b.iter().enumerate().fold(0u8, |v, (i, b)| v | (*b as u8) << (7 - i));
        if zeros >= 2 && b <= 3 {
            new.push(3);
            zeros = 0;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        new.push(b);
    }
    out.extend(new);
    out.extend(&data[end..]);
    out
}

struct SoftAv1 {
    ctx: rav1e::Context<u8>,
}
impl SoftAv1 {
    fn new(w: u32, h: u32, (num, den): (u32, u32), quality: u32) -> std::result::Result<SoftAv1, String> {
        use rav1e::prelude::*;
        let mut e = EncoderConfig::with_speed_preset(9);
        (e.width, e.height) = (w as usize, h as usize);
        e.time_base = Rational::new(den as u64, num as u64);
        e.color_description = Some(ColorDescription { color_primaries: ColorPrimaries::BT709, transfer_characteristics: TransferCharacteristics::BT709, matrix_coefficients: MatrixCoefficients::BT709 });
        e.pixel_range = PixelRange::Limited;
        e.chroma_sample_position = ChromaSamplePosition::Vertical;
        e.quantizer = (quality * 5) as usize;
        e.max_key_frame_interval = (num * 2 / den).max(1) as u64;
        e.tiles = rayon::current_num_threads().min(16);
        let ctx = Config::new().with_encoder_config(e).new_context().map_err(|e| e.to_string())?;
        Ok(SoftAv1 { ctx })
    }
    fn drain(&mut self, out: &mut Vec<Packet>) -> std::result::Result<(), String> {
        use rav1e::prelude::*;
        loop {
            match self.ctx.receive_packet() {
                Ok(p) => out.push(crate::Packet { data: p.data, key: p.frame_type == FrameType::KEY, order: p.input_frameno as u32 }),
                Err(EncoderStatus::Encoded) => {}
                Err(EncoderStatus::NeedMoreData | EncoderStatus::LimitReached) => return Ok(()),
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}
impl Encoder for SoftAv1 {
    fn encode(&mut self, p: &RgbaImage, out: &mut Vec<Packet>) -> std::result::Result<(), String> {
        let (w, h) = (p.width() as usize, p.height() as usize);
        let i = color::to_i420(p);
        let mut f = self.ctx.new_frame();
        for (plane, (from, stride)) in f.planes.iter_mut().zip([(0, w), (w * h, w / 2), (w * h * 5 / 4, w / 2)]) {
            let n = if from == 0 { w * h } else { w * h / 4 };
            plane.copy_from_raw_u8(&i[from..from + n], stride, 1);
        }
        self.ctx.send_frame(f).map_err(|e| e.to_string())?;
        self.drain(out)
    }
    fn finish(&mut self, out: &mut Vec<Packet>) -> std::result::Result<(), String> {
        self.ctx.flush();
        self.drain(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn soft_h264() {
        let mut e = SoftH264::new(64, 64, (24, 1), 20).unwrap();
        let (mut out, mut header) = (vec![], vec![]);
        for i in 0..60u8 {
            e.encode(&RgbaImage::from_fn(64, 64, |x, y| image::Rgba([x as u8 * 3 + i, y as u8, 9, 255])), &mut out).unwrap();
        }
        e.finish(&mut out).unwrap();
        assert_eq!(out.len(), 60);
        assert!(out.iter().enumerate().all(|(i, p)| p.order == i as u32 && p.key == (i % 24 == 0)), "{:?}", out.iter().map(|p| p.key).collect::<Vec<_>>());
        bitstream::sample(Codec::H264, &out[0].data, &mut header);
        assert!(bitstream::config(Codec::H264, &header).is_some());
    }
}
