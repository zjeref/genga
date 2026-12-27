//! Pictures of a film file, for MOVIE strips.

use crate::{
    Codec, bitstream, ffmpeg_program, mp4,
    nvdec::{Format, Nvdec, Raw},
    softdec::SoftH264,
};
use image::{AnimationDecoder, RgbaImage};
use genga_core::{Error, Result};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
};

type Res<T> = std::result::Result<T, String>;

/// A film file: MP4, MOV, MKV and WebM on NVIDIA cards, everything an installed `ffmpeg` reads, H.264
/// on any computer, and animated GIF, WebP and PNG.
pub struct Movie {
    source: Source,
    info: MovieInfo,
    current: Option<Arc<RgbaImage>>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct MovieInfo {
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub seconds: f32,
}
enum Source {
    /// decoded in this process
    File(FilmFile),
    Program(Program),
    /// pictures with the time they end, repeated for ever
    Loop(Vec<(f32, Arc<RgbaImage>)>),
}

impl Movie {
    pub fn open(path: impl AsRef<Path>) -> Result<Movie> {
        let path = path.as_ref();
        let mut head = vec![0; 16];
        let n = File::open(path).and_then(|mut f| f.read(&mut head)).map_err(|e| Error::io(path, e))?;
        head.truncate(n);
        if head.starts_with(b"GIF8") || head.starts_with(b"\x89PNG") || head.get(8..12) == Some(b"WEBP") {
            let (source, info) = pictures(path).map_err(|e| Error::invalid(format!("{}: {e}", path.display())))?;
            return Ok(Movie { source, info, current: None });
        }
        let film = |r: (FilmFile, MovieInfo)| Movie { source: Source::File(r.0), info: r.1, current: None };
        match FilmFile::open(path, false) {
            Ok(m) => Ok(film(m)),
            Err(why) => match Program::open(path).map(|(p, info)| Movie { source: Source::Program(p), info, current: None }).or_else(|e| FilmFile::open(path, true).map(film).map_err(|_| e)) {
                Ok(m) => Ok(m),
                Err(e) => Err(Error::unsupported(format!("cannot read the film {}: {why}; {e}. Install ffmpeg (or set GENGA_FFMPEG to the program) or convert the film to MP4 with H.264", path.display()))),
            },
        }
    }
    pub fn info(&self) -> MovieInfo {
        self.info
    }
    /// The picture shown at a time; the first or last one outside of the film. Fastest when times go
    /// up.
    pub fn at(&mut self, seconds: f64) -> Result<Arc<RgbaImage>> {
        let t = if seconds.is_finite() { seconds.max(0.0) } else { 0.0 };
        self.try_at(t).map_err(Error::other)
    }
    fn try_at(&mut self, t: f64) -> Res<Arc<RgbaImage>> {
        let new = match &mut self.source {
            Source::File(c) => c.at(t)?,
            Source::Program(p) => p.at(t)?,
            Source::Loop(v) => {
                let t = t as f32 % self.info.seconds.max(1e-3);
                return Ok(v[v.partition_point(|p| p.0 <= t).min(v.len() - 1)].1.clone());
            }
        };
        if let Some(p) = new {
            self.current = Some(Arc::new(p));
        }
        self.current.clone().ok_or("the film has no pictures".into())
    }
}

/// GIF, WebP and PNG, one picture or many.
fn pictures(path: &Path) -> Res<(Source, MovieInfo)> {
    use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let c = std::io::Cursor::new(&bytes);
    let e = |e: image::ImageError| e.to_string();
    let frames = match &bytes[..4] {
        b"GIF8" => GifDecoder::new(c).map_err(e)?.into_frames(),
        b"RIFF" => WebPDecoder::new(c).map_err(e).and_then(|d| if d.has_animation() { Ok(d.into_frames()) } else { Err("no animation in this WebP; use an IMAGE strip".into()) })?,
        _ => PngDecoder::new(c).and_then(|d| Ok(if d.is_apng()? { Some(d.apng()?.into_frames()) } else { None })).map_err(e)?.ok_or("no animation in this PNG; use an IMAGE strip")?,
    };
    let (mut v, mut end, mut size) = (vec![], 0.0, 0);
    for f in frames {
        let f = f.map_err(e)?;
        let (num, den) = f.delay().numer_denom_ms();
        // browsers show "no delay" as 1/10 s
        let ms = num as f32 / den.max(1) as f32;
        end += if ms < 10.5 { 0.1 } else { ms / 1000.0 };
        size += f.buffer().len();
        if size > 2 << 30 {
            return Err("this animation needs more than 2 GB; convert it to MP4".into());
        }
        v.push((end, Arc::new(f.into_buffer())));
    }
    let first = v.first().ok_or("no pictures inside")?.1.clone();
    let info = MovieInfo { width: first.width(), height: first.height(), fps: v.len() as f32 / end, seconds: end };
    Ok((Source::Loop(v), info))
}

enum Dec {
    Card(Nvdec),
    Soft(Box<SoftH264>),
}
impl Dec {
    /// Forget everything; the next packet is a key picture. Pictures before `from` are not returned.
    fn restart(&mut self, from: i64) -> Res<()> {
        match self {
            Dec::Card(d) => d.restart(from),
            Dec::Soft(d) => Ok(d.restart(from)),
        }
    }
    fn skip_to(&mut self, from: i64) {
        match self {
            Dec::Card(d) => d.skip_to(from),
            Dec::Soft(d) => d.skip_to(from),
        }
    }
    fn feed(&mut self, packet: Option<(&[u8], i64)>) -> Res<()> {
        match self {
            Dec::Card(d) => d.feed(packet),
            Dec::Soft(d) => d.feed(packet),
        }
    }
    fn picture(&mut self) -> Option<Raw> {
        match self {
            Dec::Card(d) => d.picture(),
            Dec::Soft(d) => d.picture(),
        }
    }
}
/// A film file that is read and decoded in this process.
struct FilmFile {
    dec: Dec,
    file: Option<File>,
    /// in decoding order
    packets: Vec<Packet>,
    /// times of the shown pictures, sorted
    times: Vec<i64>,
    scale: f64,
    rotation: u32,
    /// parameter sets, and the size of the length prefixes to replace by start codes (0 = none)
    header: Vec<u8>,
    prefix: usize,
    av1: bool,
    next: usize,
    shown: Option<i64>,
}
struct Packet {
    time: i64,
    key: bool,
    data: Data,
}
enum Data {
    /// place in the file
    At(u64, usize),
    Here(Box<[u8]>),
}
impl FilmFile {
    fn open(path: &Path, soft: bool) -> Res<(FilmFile, MovieInfo)> {
        let mut colr = None;
        let tracks = mp4::read(path).map_err(|e| e.to_string())?;
        let (format, header, prefix, packets, scale, rotation, length) = match tracks.into_iter().find(|t| &t.handler == b"vide" && !t.samples.is_empty()) {
            Some(t) => {
                let (format, kind) = match &t.codec {
                    b"avc1" | b"avc3" => (Format::H264, Some((Codec::H264, b"avcC", 4))),
                    b"hvc1" | b"hev1" => (Format::Hevc, Some((Codec::Hevc, b"hvcC", 21))),
                    b"av01" => (Format::Av1, None),
                    b"vp09" => (Format::Vp9, None),
                    c => return Err(format!("the graphics card does not decode \"{}\" films", String::from_utf8_lossy(c))),
                };
                colr = t.config.iter().find(|c| &c.0 == b"colr").map(|c| c.1.clone());
                let prefix = kind.and_then(|(_, k, at)| t.config.iter().find(|c| &c.0 == k)?.1.get(at).map(|b| (b & 3) as usize + 1)).unwrap_or(0);
                let header = match kind {
                    Some(k) => bitstream::parameter_sets(k.0, &t.config),
                    None => t.config.iter().find(|c| &c.0 == b"av1C").and_then(|c| c.1.get(4..)).unwrap_or(&[]).to_vec(),
                };
                let end = t.edit.filter(|e| e.1 > 0.0).map(|e| (e.1 * t.timescale as f64).round() as i64);
                let packets = t.samples.iter().map(|s| Packet { time: s.pts, key: s.key, data: Data::At(s.offset, s.size as usize) }).collect::<Vec<_>>();
                (format, header, prefix, packets, t.timescale as f64, t.rotation, end)
            }
            None => crate::audio::guarded(|| Ok(matroska(path))).map_err(|e| e.to_string())??,
        };
        let mut times: Vec<i64> = packets.iter().map(|p| p.time).filter(|t| *t >= 0 && length.is_none_or(|l| *t < l)).collect();
        times.sort();
        times.dedup();
        let (first, last) = (*times.first().ok_or("no pictures in this film")?, *times.last().unwrap());
        let step = (last - first) as f64 / (times.len() - 1).max(1) as f64;
        let seconds = length.map_or((last - first) as f64 + step, |l| l as f64) / scale;
        let info = MovieInfo { fps: if step > 0.0 { (scale / step) as f32 } else { 0.0 }, seconds: seconds as f32, ..Default::default() };
        let file = File::open(path).ok();
        let av1 = format == Format::Av1;
        let dec = match (soft, format) {
            (false, _) => Dec::Card(Nvdec::new(format)?),
            (true, Format::H264) => Dec::Soft(Box::new(SoftH264::new(colr.as_deref()))),
            _ => return Err("only H.264 films can be read without a graphics card".into()),
        };
        let mut c = FilmFile { dec, file, packets, times, scale, rotation, header, prefix, av1, next: 0, shown: None };
        let p = c.at(0.0)?.ok_or("no pictures in this film")?;
        c.shown = None;
        Ok((c, MovieInfo { width: p.width(), height: p.height(), ..info }))
    }
    fn at(&mut self, t: f64) -> Res<Option<RgbaImage>> {
        // half a tick of tolerance for rounded times
        let tick = (t * self.scale + 0.5).floor() as i64;
        let want = self.times[self.times.partition_point(|x| *x <= tick).max(1) - 1];
        if self.shown == Some(want) {
            return Ok(None);
        }
        let key = self.packets.iter().rposition(|p| p.key && p.time <= want).unwrap_or(0);
        if self.shown.is_none_or(|s| s > want) || key > self.next {
            self.dec.restart(want)?;
            self.next = key;
        } else {
            self.dec.skip_to(want);
        }
        let mut ended = false;
        loop {
            while let Some(p) = self.dec.picture() {
                if p.time >= want {
                    self.shown = Some(want);
                    return Ok(Some(turn(p.to_rgba(), self.rotation)));
                }
            }
            if ended {
                // damaged at this place: keep what was there
                self.shown = None;
                return Ok(None);
            }
            match self.packets.get(self.next) {
                Some(p) => {
                    let read;
                    let raw = match (&p.data, &mut self.file) {
                        (Data::Here(b), _) => &b[..],
                        (Data::At(at, n), Some(f)) => {
                            let mut b = vec![0; *n];
                            f.seek(SeekFrom::Start(*at)).and_then(|_| f.read_exact(&mut b)).map_err(|e| e.to_string())?;
                            read = b;
                            &read[..]
                        }
                        _ => return Err("the film is gone".into()),
                    };
                    let mut data = if self.av1 { vec![0x12, 0] } else { vec![] };
                    if p.key && !(self.av1 && bitstream::obus(raw).iter().any(|o| o.0 == 1)) {
                        data.extend(&self.header);
                    }
                    if self.prefix > 0 { data.extend(bitstream::annex_b(raw, self.prefix)) } else { data.extend(raw) }
                    self.next += 1;
                    self.dec.feed(Some((&data, p.time)))?;
                }
                None => {
                    self.dec.feed(None)?;
                    ended = true;
                }
            }
        }
    }
}
fn turn(p: RgbaImage, degrees: u32) -> RgbaImage {
    match degrees {
        90 => image::imageops::rotate90(&p),
        180 => image::imageops::rotate180(&p),
        270 => image::imageops::rotate270(&p),
        _ => p,
    }
}
type Opened = (Format, Vec<u8>, usize, Vec<Packet>, f64, u32, Option<i64>);
/// Films in .mkv and .webm files.
fn matroska(path: &Path) -> Res<Opened> {
    use symphonia::core::{codecs::video::well_known::*, formats::TrackType, io::MediaSourceStream};
    let file = File::open(path).map_err(|e| e.to_string())?;
    if file.metadata().is_ok_and(|m| m.len() > 2 << 30) {
        return Err("this file is too big for the built-in reader".into());
    }
    let mut f = symphonia::default::get_probe().probe(&Default::default(), MediaSourceStream::new(Box::new(file), Default::default()), Default::default(), Default::default()).map_err(|_| "not a film file the built-in reader knows")?;
    let t = f.default_track(TrackType::Video).ok_or("no film in this file")?;
    let (id, scale) = (t.id, t.time_base.map_or(1000.0, |b| b.denom.get() as f64 / b.numer.get() as f64));
    let p = t.codec_params.as_ref().and_then(|p| p.video()).ok_or("no film the built-in reader knows")?;
    let extra = p.extra_data.first().map(|e| e.data.to_vec()).unwrap_or_default();
    let (format, header, prefix) = match p.codec {
        CODEC_ID_H264 => (Format::H264, bitstream::parameter_sets(Codec::H264, &[(*b"avcC", extra.clone())]), extra.get(4).map_or(4, |b| (b & 3) as usize + 1)),
        CODEC_ID_HEVC => (Format::Hevc, bitstream::parameter_sets(Codec::Hevc, &[(*b"hvcC", extra.clone())]), extra.get(21).map_or(4, |b| (b & 3) as usize + 1)),
        CODEC_ID_AV1 => (Format::Av1, extra.get(4..).unwrap_or(&[]).to_vec(), 0),
        CODEC_ID_VP8 => (Format::Vp8, vec![], 0),
        CODEC_ID_VP9 => (Format::Vp9, vec![], 0),
        _ => return Err("the graphics card does not decode this kind of film".into()),
    };
    let mut packets = vec![];
    while let Ok(Some(p)) = f.next_packet() {
        if p.track_id == id {
            packets.push(Packet { time: p.pts.get(), key: is_key(format, &p.data, prefix), data: Data::Here(p.data) });
        }
    }
    if let Some(p) = packets.first_mut() {
        p.key = true;
    }
    Ok((format, header, prefix, packets, scale, 0, None))
}
fn is_key(f: Format, d: &[u8], prefix: usize) -> bool {
    let first = d.first().copied().unwrap_or(0);
    let mut i = 0;
    let mut nal = |hit: fn(u8) -> bool| {
        while let Some(n) = d.get(i..i + prefix) {
            if d.get(i + prefix).is_some_and(|b| hit(*b)) {
                return true;
            }
            i += prefix + n.iter().fold(0, |n, b| n << 8 | *b as usize);
        }
        false
    };
    match f {
        Format::H264 => nal(|b| b & 31 == 5),
        Format::Hevc => nal(|b| (16..=21).contains(&((b >> 1) & 63))),
        Format::Av1 => bitstream::obus(d).iter().any(|o| o.0 == 1),
        Format::Vp8 => first & 1 == 0,
        // frame marker, profile 0..2, not "show existing", key frame
        Format::Vp9 => first >> 6 == 2 && first & 0b1100 == 0,
    }
}

/// Decoding through an installed `ffmpeg`.
struct Program {
    path: PathBuf,
    fps: f64,
    m709: bool,
    child: Option<(Child, BufReader<std::process::ChildStdout>)>,
    /// number of the picture that comes next
    next: i64,
    shown: Option<i64>,
}
impl Program {
    fn open(path: &Path) -> Res<(Program, MovieInfo)> {
        let program = ffmpeg_program().ok_or("no ffmpeg program installed")?;
        let o = Command::new(program).args(["-hide_banner", "-i"]).arg(path).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&o.stderr);
        let info = probe(&text).ok_or_else(|| format!("ffmpeg says: {}", text.lines().last().unwrap_or("nothing")))?;
        let (num, den) = mp4::rational(info.fps);
        let m709 = info.height >= 720 && !["bt709", "bt470", "smpte170", "bt2020"].iter().any(|c| text.contains(c));
        let mut p = Program { path: path.into(), fps: num as f64 / den as f64, m709, child: None, next: 0, shown: None };
        let first = p.at(0.0)?.ok_or("ffmpeg found no pictures")?;
        p.shown = None;
        Ok((p, MovieInfo { width: first.width(), height: first.height(), ..info }))
    }
    fn at(&mut self, t: f64) -> Res<Option<RgbaImage>> {
        let want = (t * self.fps + 1e-3).floor() as i64;
        if self.shown == Some(want) {
            return Ok(None);
        }
        if self.child.is_none() || want < self.next || want > self.next + 60 {
            if self.child.is_none() && self.shown.is_some_and(|s| want > s) {
                return Ok(None); // past the end
            }
            self.start(want)?;
        }
        loop {
            let Some((_, out)) = &mut self.child else { return Ok(None) };
            match pam(out) {
                Some(p) => {
                    self.next += 1;
                    if self.next > want {
                        self.shown = Some(want);
                        return Ok(Some(p));
                    }
                    self.shown = Some(self.next - 1);
                }
                None => {
                    self.stop();
                    self.shown = Some(self.next.max(1) - 1);
                    return Ok(None);
                }
            }
        }
    }
    fn start(&mut self, at: i64) -> Res<()> {
        self.stop();
        let matrix = if self.m709 { "scale=in_color_matrix=bt709:out_range=pc:flags=bilinear+accurate_rnd+full_chroma_int," } else { "scale=out_range=pc:flags=bilinear+accurate_rnd+full_chroma_int," };
        let mut c = Command::new(ffmpeg_program().ok_or("no ffmpeg program installed")?);
        c.args(["-v", "error", "-ss", &format!("{:.6}", at as f64 / self.fps), "-i"]).arg(&self.path);
        c.args(["-map", "0:v:0", "-an", "-vf", &format!("fps={},{matrix}format=rgba", self.fps), "-c:v", "pam", "-f", "image2pipe", "-"]);
        let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("ffmpeg did not start: {e}"))?;
        let out = BufReader::with_capacity(1 << 20, child.stdout.take().ok_or("ffmpeg has no output")?);
        self.child = Some((child, out));
        self.next = at;
        Ok(())
    }
    fn stop(&mut self) {
        if let Some((mut c, _)) = self.child.take() {
            c.kill().ok();
            c.wait().ok();
        }
    }
}
impl Drop for Program {
    fn drop(&mut self) {
        self.stop();
    }
}
/// What `ffmpeg -i` prints about a film.
fn probe(text: &str) -> Option<MovieInfo> {
    let line = text.lines().find(|l| l.contains("Video:"))?;
    let fps = [" fps", " tbr"].iter().find_map(|u| line.split(", ").find_map(|p| p.trim().strip_suffix(u)?.trim().parse::<f32>().ok())).unwrap_or(25.0);
    let time = text.lines().find_map(|l| l.trim().strip_prefix("Duration: "))?.split(',').next()?;
    let seconds = time.split(':').try_fold(0.0, |s, p| Some(s * 60.0 + p.trim().parse::<f32>().ok()?)).unwrap_or(0.0);
    let (width, height) = line.split([' ', ',']).find_map(|p| p.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))))?;
    Some(MovieInfo { width, height, fps, seconds })
}
fn pam(r: &mut impl BufRead) -> Option<RgbaImage> {
    let (mut w, mut h) = (0, 0);
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).ok()? == 0 {
            return None;
        }
        match l.trim().split_once(' ') {
            Some(("WIDTH", v)) => w = v.parse().ok()?,
            Some(("HEIGHT", v)) => h = v.parse().ok()?,
            None if l.trim() == "ENDHDR" => break,
            _ => {}
        }
    }
    let mut p = RgbaImage::new(w, h);
    r.read_exact(&mut p).ok()?;
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Without a graphics card the pictures must be the same, in any order they are asked for.
    #[test]
    fn decoding_on_the_processor() {
        for (w, h) in [(320, 180), (76, 42)] {
            let f = std::env::temp_dir().join(format!("genga-soft-{}-{w}.mp4", std::process::id()));
            let mut v = crate::VideoWriter::create(&f, &crate::VideoOptions { width: w, height: h, fps: 25.0, quality: 16 }, None).unwrap();
            // a bright bar that wanders over a slope
            let picture = |k: u32| RgbaImage::from_fn(w, h, |x, y| if (x / 8) == k { image::Rgba([255, 200, 40, 255]) } else { image::Rgba([(x * 255 / w) as u8, (y * 255 / h) as u8, 90, 255]) });
            (0..w / 8).for_each(|k| v.write(&picture(k)).unwrap());
            v.finish().unwrap();
            let (c, info) = FilmFile::open(&f, true).unwrap();
            let mut m = Movie { source: Source::File(c), info, current: None };
            assert_eq!((info.width, info.height, info.fps), (w, h, 25.0));
            for k in (0..w / 8).chain([7, 3, 8, 0]) {
                let (a, b) = (m.at((k as f64 + 0.5) / 25.0).unwrap(), picture(k));
                for (x, y) in [(k * 8 + 4, h / 2), ((k * 8 + 20) % (w - 4), h / 4), (w / 2, h / 2)] {
                    let (p, q) = (a.get_pixel(x, y), b.get_pixel(x, y));
                    let edge = (x / 8).abs_diff(k) == 1 || w / 2 / 8 == k;
                    assert!(edge || (0..3).all(|i| p[i].abs_diff(q[i]) < 14), "{w} picture {k} at {x},{y}: {p:?} {q:?}");
                }
            }
            std::fs::remove_file(&f).ok();
        }
    }
    #[test]
    fn what_ffmpeg_prints() {
        let t = "Input #0, mov,mp4, from 'x.mp4':\n  Duration: 00:01:05.50, start: 0.000000, bitrate: 5001 kb/s\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 1920x1080 [SAR 1:1 DAR 16:9], 4999 kb/s, 23.98 fps, 23.98 tbr, 24k tbn (default)\n";
        assert_eq!(probe(t), Some(MovieInfo { width: 1920, height: 1080, fps: 23.98, seconds: 65.5 }));
        assert_eq!(probe("x.txt: Invalid data found"), None);
    }
}
