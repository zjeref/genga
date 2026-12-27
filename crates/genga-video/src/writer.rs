//! [`VideoWriter`]: pictures and sound in, one finished file out.

use crate::{Audio, bitstream, mp4};
use image::RgbaImage;
use genga_core::{Error, Result};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    /// plays everywhere
    #[default]
    #[serde(alias = "avc")]
    H264,
    /// about 30 % smaller; not in every browser
    #[serde(alias = "h265")]
    Hevc,
    /// smallest; current browsers and phones
    Av1,
}
impl Codec {
    pub fn label(self) -> &'static str {
        match self {
            Codec::H264 => "H.264",
            Codec::Hevc => "HEVC",
            Codec::Av1 => "AV1",
        }
    }
}

/// An encoded picture.
pub struct Packet {
    pub data: Vec<u8>,
    pub key: bool,
    /// number of the picture it shows
    pub order: u32,
}

/// What every video encoder does. Packets come out in decoding order, some calls later.
pub(crate) trait Encoder: Send {
    fn encode(&mut self, picture: &RgbaImage, out: &mut Vec<Packet>) -> std::result::Result<(), String>;
    fn finish(&mut self, out: &mut Vec<Packet>) -> std::result::Result<(), String>;
}

#[derive(Clone, Debug)]
pub struct VideoOptions {
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    /// 0 (best) .. 51; 18 looks lossless
    pub quality: u32,
}

/// Writes .mp4/.mov (H.264 + AAC, plays everywhere), .webm (AV1 + Opus), .gif, .webp or .apng by
/// extension. Uses the graphics card's encoder when there is one. The file appears under its name
/// only when `finish` succeeded.
pub struct VideoWriter {
    path: PathBuf,
    part: PathBuf,
    size: (u32, u32),
    /// even, as 4:2:0 video needs it
    padded: (u32, u32),
    count: u32,
    name: String,
    notes: Vec<String>,
    kind: Kind,
}
enum Kind {
    Film(Box<Film>),
    Animation(crate::gif::Animation),
}
struct Film {
    codec: Codec,
    encoder: Box<dyn Encoder>,
    header: Vec<u8>,
    out: Container,
    packets: Vec<Packet>,
    sound: Option<mpsc::Receiver<Vec<Vec<u8>>>>,
}
enum Container {
    Mp4(mp4::Writer),
    WebM(crate::webm::Writer),
}

impl VideoWriter {
    pub fn create(path: impl AsRef<Path>, o: &VideoOptions, audio: Option<&Audio>) -> Result<VideoWriter> {
        Self::create_with(path, o, audio.map(|a| Arc::new(a.clone())), None)
    }
    /// The same with a choice of codec, and without copying the sound.
    pub fn create_with(path: impl AsRef<Path>, o: &VideoOptions, audio: Option<Arc<Audio>>, codec: Option<Codec>) -> Result<VideoWriter> {
        let path = path.as_ref().to_path_buf();
        if o.width == 0 || o.height == 0 {
            return Err(Error::invalid("a film needs a width and height of at least 1"));
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // its own for every film: two that are made at once under one name must not share it
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let part = path.with_file_name(format!(".{name}.{}-{}.part", std::process::id(), COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(d).map_err(|e| Error::io(d, e))?;
        }
        let audio = audio.filter(|a| !a.left.is_empty() && a.rate > 0);
        let mut w = VideoWriter { path, part, size: (o.width, o.height), padded: (o.width.next_multiple_of(2), o.height.next_multiple_of(2)), count: 0, name: String::new(), notes: vec![], kind: Kind::Animation(Default::default()) };
        match &*ext {
            "mp4" | "m4v" | "mov" | "webm" => w.open_film(o, audio, codec, &ext)?,
            "gif" | "webp" | "apng" | "png" => {
                if audio.is_some() {
                    w.notes.push(format!(".{ext} has no sound; use .mp4 for a film with sound"));
                }
                w.name = format!("animated {}", if ext == "gif" { "GIF" } else if ext == "webp" { "WebP" } else { "PNG" });
                w.kind = Kind::Animation(crate::gif::Animation::create(&w.part, &ext, o)?);
            }
            _ => return Err(Error::invalid(format!("cannot write \".{ext}\" films; use .mp4 (plays everywhere), .mov, .webm, .gif, .webp or .apng, or a picture sequence like \"shot_####.png\""))),
        }
        Ok(w)
    }
    fn open_film(&mut self, o: &VideoOptions, audio: Option<Arc<Audio>>, codec: Option<Codec>, ext: &str) -> Result<()> {
        let webm = ext == "webm";
        let codec = codec.unwrap_or(if webm { Codec::Av1 } else { Codec::H264 });
        if webm && codec != Codec::Av1 {
            return Err(Error::invalid(format!(".webm holds AV1, not {}; use .mp4 for that or leave \"codec\" out", codec.label())));
        }
        if self.padded != self.size {
            self.notes.push(format!("video needs an even width and height: {}x{} became {}x{} (last column or row repeated)", o.width, o.height, self.padded.0, self.padded.1));
        }
        let (encoder, name) = crate::encoders::open(codec, self.padded, o, &self.part, &mut self.notes)?;
        self.name = name;
        let mut sound = None;
        let io = |e| Error::io(&self.path, e);
        let out = if webm {
            let packets = audio.map(|a| {
                let (track, rx) = crate::sound_out::opus(a);
                sound = Some(rx);
                track
            });
            Container::WebM(crate::webm::Writer::create(&self.part, self.padded, o.fps, packets).map_err(io)?)
        } else {
            let mut tracks = vec![mp4::Track::video(self.padded.0, self.padded.1, o.fps)];
            if let Some(a) = audio {
                let (track, rx) = crate::sound_out::aac(a)?;
                tracks.push(track);
                sound = Some(rx);
            }
            let brand = match codec {
                Codec::H264 => b"avc1",
                Codec::Hevc => b"hvc1",
                Codec::Av1 => b"av01",
            };
            Container::Mp4(mp4::Writer::create(&self.part, brand, ext == "mov", tracks).map_err(io)?)
        };
        self.kind = Kind::Film(Box::new(Film { codec, encoder, header: vec![], out, packets: vec![], sound }));
        Ok(())
    }
    /// Which encoder is in use, for people.
    pub fn encoder_name(&self) -> String {
        self.name.clone()
    }
    /// Things worth telling the user: padding, a slower encoder than hoped for...
    pub fn notes(&self) -> &[String] {
        &self.notes
    }
    pub fn write(&mut self, frame: &RgbaImage) -> Result<()> {
        if frame.dimensions() != self.size {
            return Err(Error::invalid(format!("picture {} is {}x{}, the film is {}x{}", self.count, frame.width(), frame.height(), self.size.0, self.size.1)));
        }
        self.count += 1;
        match &mut self.kind {
            Kind::Animation(a) => a.write(frame),
            Kind::Film(f) => {
                let padded;
                let mut p = frame;
                if self.padded != self.size {
                    padded = RgbaImage::from_fn(self.padded.0, self.padded.1, |x, y| *frame.get_pixel(x.min(self.size.0 - 1), y.min(self.size.1 - 1)));
                    p = &padded;
                }
                f.encoder.encode(p, &mut f.packets).map_err(Error::other)?;
                f.store().map_err(|e| Error::io(&self.path, e))
            }
        }
    }
    pub fn finish(mut self) -> Result<()> {
        if self.count == 0 {
            return Err(Error::invalid("a film needs at least one picture"));
        }
        let kind = std::mem::replace(&mut self.kind, Kind::Animation(Default::default()));
        match kind {
            Kind::Animation(a) => a.finish()?,
            Kind::Film(f) => f.finish().map_err(|e| Error::other(format!("{}: {e}", self.path.display())))?,
        }
        std::fs::rename(&self.part, &self.path).map_err(|e| Error::io(&self.path, e))
    }
}
/// A film that was not finished leaves nothing behind.
impl Drop for VideoWriter {
    fn drop(&mut self) {
        self.kind = Kind::Animation(Default::default());
        std::fs::remove_file(&self.part).ok();
    }
}

impl Film {
    fn store(&mut self) -> std::io::Result<()> {
        for p in std::mem::take(&mut self.packets) {
            let mut data = bitstream::sample(self.codec, &p.data, &mut self.header);
            // players start at any key picture, so each needs its header (NVENC leaves it out at cuts)
            if self.codec == Codec::Av1 && p.key && !bitstream::obus(&data).iter().any(|o| o.0 == 1) {
                data.splice(..0, self.header.iter().copied());
            }
            match &mut self.out {
                Container::Mp4(w) => {
                    w.sample(0, &data, p.key, p.order)?;
                    // sound follows the picture in pieces of half a second
                    let at = w.seconds(0);
                    while let Some(rx) = self.sound.as_ref().filter(|_| w.seconds(1) + 0.5 <= at) {
                        match rx.recv() {
                            Ok(v) => v.iter().try_for_each(|a| w.sample(1, a, true, 0))?,
                            Err(_) => self.sound = None,
                        }
                    }
                }
                Container::WebM(w) => {
                    let at = w.time(p.order);
                    while let Some(rx) = self.sound.as_ref().filter(|_| w.sound_time() < at) {
                        match rx.recv() {
                            Ok(v) => v.iter().for_each(|a| w.sound(a)),
                            Err(_) => self.sound = None,
                        }
                    }
                    w.video(&data, p.key, p.order, &self.header)?;
                }
            }
        }
        Ok(())
    }
    fn finish(mut self) -> std::result::Result<(), String> {
        self.encoder.finish(&mut self.packets)?;
        self.store().map_err(|e| e.to_string())?;
        match self.out {
            Container::Mp4(mut w) => {
                for a in self.sound.iter().flatten().flatten() {
                    w.sample(1, &a, true, 0).map_err(|e| e.to_string())?;
                }
                let (kind, config) = bitstream::config(self.codec, &self.header).ok_or("the encoder sent no header")?;
                w.tracks[0].set_codec(&kind, &config);
                w.finish()
            }
            Container::WebM(mut w) => {
                for a in self.sound.iter().flatten().flatten() {
                    w.sound(&a);
                }
                w.finish()
            }
        }
        .map_err(|e| e.to_string())
    }
}
