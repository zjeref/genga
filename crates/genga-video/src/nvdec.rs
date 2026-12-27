//! The video decoder on NVIDIA graphics cards.

use crate::color::Yuv;
use mini_cuda::{CUresult, ContextScope, driver::try_init_driver};
use mini_nvcodec::{cuvid_sys::*, loader::CuvidApi, try_init_cuvid};
use std::{collections::VecDeque, ffi::c_void, ptr::null_mut};

type Res<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    H264,
    Hevc,
    Vp8,
    Vp9,
    Av1,
}
/// A decoded picture, still in video colours (NV12).
pub struct Raw {
    pub time: i64,
    pub width: usize,
    pub height: usize,
    pitch: usize,
    y: Vec<u8>,
    uv: Vec<u8>,
    full: bool,
    m601: bool,
}
impl Raw {
    pub fn new(time: i64, (width, height): (usize, usize), (y, uv): (Vec<u8>, Vec<u8>), full: bool, m601: bool) -> Raw {
        Raw { time, width, height, pitch: width, y, uv, full, m601 }
    }
    pub fn to_rgba(&self) -> image::RgbaImage {
        crate::color::to_rgba(&Yuv { y: &self.y, y_stride: self.pitch, uv: &self.uv, uv_stride: self.pitch, full: self.full, m601: self.m601 }, self.width, self.height)
    }
}

/// Packets go in in decoding order, pictures come out in the order they are shown.
pub struct Nvdec {
    api: &'static CuvidApi,
    parser: CUvideoparser,
    codec: cudaVideoCodec,
    state: *mut State,
}
/// What the driver's callbacks work on.
struct State {
    api: &'static CuvidApi,
    decoder: CUvideodecoder,
    size: (usize, usize),
    coded: (u32, u32),
    progressive: bool,
    full: bool,
    m601: bool,
    out: VecDeque<Raw>,
    /// earlier pictures are decoded but not copied out
    from: i64,
    error: Option<String>,
}
// SAFETY: the driver serialises calls per parser and decoder; `&mut self` keeps it to one thread
unsafe impl Send for Nvdec {}

fn check(r: CUresult, what: &str) -> Res<()> {
    if r == CUresult::CUDA_SUCCESS { Ok(()) } else { Err(format!("the graphics card could not {what} ({r:?})")) }
}
fn zero<T>() -> T {
    // SAFETY: only used for the plain C structs of the decoder interface
    unsafe { std::mem::zeroed() }
}

impl Nvdec {
    pub fn new(f: Format) -> Res<Nvdec> {
        let api = try_init_cuvid().ok_or("no NVIDIA video decoder")?;
        let _scope = ContextScope::primary(0).map_err(|e| e.to_string())?;
        let codec = match f {
            Format::H264 => cudaVideoCodec::H264,
            Format::Hevc => cudaVideoCodec::HEVC,
            Format::Vp8 => cudaVideoCodec::VP8,
            Format::Vp9 => cudaVideoCodec::VP9,
            Format::Av1 => cudaVideoCodec::AV1,
        };
        let state = Box::into_raw(Box::new(State { api, decoder: null_mut(), size: (0, 0), coded: (0, 0), progressive: true, full: false, m601: false, out: VecDeque::new(), from: i64::MIN, error: None }));
        let mut d = Nvdec { api, parser: null_mut(), codec, state };
        d.restart(i64::MIN)?;
        Ok(d)
    }
    /// Forget everything; the next packet is a key picture. Pictures before `from` are not returned.
    pub fn restart(&mut self, from: i64) -> Res<()> {
        let _scope = ContextScope::primary(0).map_err(|e| e.to_string())?;
        if !self.parser.is_null() {
            unsafe { (self.api.cuvidDestroyVideoParser)(self.parser) };
            self.parser = null_mut();
        }
        let mut p: CUVIDPARSERPARAMS = zero();
        p.CodecType = self.codec;
        p.ulMaxNumDecodeSurfaces = 1;
        p.ulClockRate = 0;
        p.pUserData = self.state.cast();
        p.pfnSequenceCallback = Some(sequence);
        p.pfnDecodePicture = Some(decode);
        p.pfnDisplayPicture = Some(display);
        // SAFETY: no callback runs outside of `feed`
        let s = unsafe { &mut *self.state };
        s.out.clear();
        s.from = from;
        s.error = None;
        check(unsafe { (self.api.cuvidCreateVideoParser)(&mut self.parser, &mut p) }, "start decoding")
    }
    /// One packet, or `None` at the end of the film.
    pub fn feed(&mut self, packet: Option<(&[u8], i64)>) -> Res<()> {
        let _scope = ContextScope::primary(0).map_err(|e| e.to_string())?;
        let mut p: CUVIDSOURCEDATAPACKET = zero();
        match packet {
            Some((data, time)) => {
                p.flags = CUVID_PKT_TIMESTAMP | CUVID_PKT_ENDOFPICTURE;
                p.payload = data.as_ptr();
                p.payload_size = data.len() as _;
                p.timestamp = time;
            }
            None => p.flags = CUVID_PKT_ENDOFSTREAM,
        }
        let r = unsafe { (self.api.cuvidParseVideoData)(self.parser, &mut p) };
        // SAFETY: the callbacks are done
        if let Some(e) = unsafe { &mut *self.state }.error.take() {
            return Err(e);
        }
        check(r, "read this film")
    }
    /// Pictures before this time are not wanted.
    pub fn skip_to(&mut self, from: i64) {
        // SAFETY: no callback runs outside of `feed`
        unsafe { &mut *self.state }.from = from;
    }
    pub fn picture(&mut self) -> Option<Raw> {
        // SAFETY: no callback runs outside of `feed`
        unsafe { &mut *self.state }.out.pop_front()
    }
}
impl Drop for Nvdec {
    fn drop(&mut self) {
        let _scope = ContextScope::primary(0);
        // SAFETY: parser first, as it calls into the state
        unsafe {
            if !self.parser.is_null() {
                (self.api.cuvidDestroyVideoParser)(self.parser);
            }
            let s = Box::from_raw(self.state);
            if !s.decoder.is_null() {
                (self.api.cuvidDestroyDecoder)(s.decoder);
            }
        }
    }
}

// The parser calls these from inside `cuvidParseVideoData`, on the same thread.
unsafe extern "C" fn sequence(user: *mut c_void, f: *mut CUVIDEOFORMAT) -> i32 {
    let (s, f) = unsafe { (&mut *user.cast::<State>(), &*f) };
    match s.start(f) {
        Ok(n) => n,
        Err(e) => {
            s.error = Some(e);
            0
        }
    }
}
unsafe extern "C" fn decode(user: *mut c_void, p: *mut CUVIDPICPARAMS) -> i32 {
    let s = unsafe { &mut *user.cast::<State>() };
    if s.decoder.is_null() {
        return 0;
    }
    match check(unsafe { (s.api.cuvidDecodePicture)(s.decoder, p) }, "decode a picture") {
        Ok(()) => 1,
        Err(e) => {
            s.error = Some(e);
            0
        }
    }
}
unsafe extern "C" fn display(user: *mut c_void, d: *mut CUVIDPARSERDISPINFO) -> i32 {
    let s = unsafe { &mut *user.cast::<State>() };
    if d.is_null() || s.decoder.is_null() {
        return 1;
    }
    let d = unsafe { &*d };
    if d.timestamp < s.from {
        return 1;
    }
    match s.copy_out(d) {
        Ok(r) => {
            s.out.push_back(r);
            1
        }
        Err(e) => {
            s.error = Some(e);
            0
        }
    }
}
impl State {
    fn start(&mut self, f: &CUVIDEOFORMAT) -> Res<i32> {
        let a = &f.display_area;
        let size = ((a.right - a.left).max(0) as usize, (a.bottom - a.top).max(0) as usize);
        let surfaces = f.min_num_decode_surfaces.max(1) as i32 + 3;
        let c = f.video_signal_description;
        self.progressive = f.progressive_sequence != 0;
        self.full = c.video_full_range_flag() != 0;
        // untagged films: the usual guess by size
        self.m601 = match c.matrix_coefficients {
            4..=6 => true,
            1 | 9 | 10 => false,
            _ => size.1 < 720,
        };
        if !self.decoder.is_null() && self.size == size && self.coded == (f.coded_width, f.coded_height) {
            return Ok(surfaces);
        }
        if !self.decoder.is_null() {
            unsafe { (self.api.cuvidDestroyDecoder)(self.decoder) };
            self.decoder = null_mut();
        }
        let mut caps: CUVIDDECODECAPS = zero();
        (caps.eCodecType, caps.eChromaFormat, caps.nBitDepthMinus8) = (f.codec, f.chroma_format, f.bit_depth_luma_minus8 as u32);
        check(unsafe { (self.api.cuvidGetDecoderCaps)(&mut caps) }, "list what it decodes")?;
        if caps.bIsSupported == 0 || f.chroma_format != cudaVideoChromaFormat::YUV420 || caps.nOutputFormatMask & 1 == 0 {
            return Err("the graphics card does not decode this kind of film (it needs 4:2:0 colours)".into());
        }
        if f.coded_width > caps.nMaxWidth || f.coded_height > caps.nMaxHeight {
            return Err(format!("the graphics card decodes films up to {}x{}", caps.nMaxWidth, caps.nMaxHeight));
        }
        let (w, h) = (size.0.next_multiple_of(2), size.1.next_multiple_of(2));
        let mut i: CUVIDDECODECREATEINFO = zero();
        (i.ulWidth, i.ulHeight) = (f.coded_width as _, f.coded_height as _);
        (i.ulMaxWidth, i.ulMaxHeight) = (f.coded_width as _, f.coded_height as _);
        i.ulNumDecodeSurfaces = surfaces as _;
        (i.CodecType, i.ChromaFormat, i.bitDepthMinus8) = (f.codec, f.chroma_format, f.bit_depth_luma_minus8 as _);
        i.ulCreationFlags = cudaVideoCreate_PreferCUVID as _;
        i.display_area = CUVIDRECT { left: a.left as i16, top: a.top as i16, right: a.left as i16 + w as i16, bottom: a.top as i16 + h as i16 };
        i.OutputFormat = cudaVideoSurfaceFormat::NV12;
        i.DeinterlaceMode = if self.progressive { cudaVideoDeinterlaceMode::WEAVE } else { cudaVideoDeinterlaceMode::ADAPTIVE };
        (i.ulTargetWidth, i.ulTargetHeight) = (w as _, h as _);
        i.ulNumOutputSurfaces = 1;
        check(unsafe { (self.api.cuvidCreateDecoder)(&mut self.decoder, &mut i) }, "start a decoder")?;
        (self.size, self.coded) = (size, (f.coded_width, f.coded_height));
        Ok(surfaces)
    }
    fn copy_out(&mut self, d: &CUVIDPARSERDISPINFO) -> Res<Raw> {
        let cuda = try_init_driver().ok_or("no CUDA driver")?;
        let mut p: CUVIDPROCPARAMS = zero();
        p.progressive_frame = self.progressive as i32;
        p.top_field_first = d.top_field_first;
        p.unpaired_field = (d.repeat_first_field < 0) as i32;
        let (mut at, mut pitch) = (0, 0);
        check(unsafe { (self.api.cuvidMapVideoFrame64)(self.decoder, d.picture_index, &mut at, &mut pitch, &mut p) }, "hand out a picture")?;
        let mut data = vec![0u8; pitch as usize * self.size.1.next_multiple_of(2) * 3 / 2];
        // SAFETY: a mapped NV12 surface has pitch * height * 3/2 bytes
        let r = unsafe { (cuda.cuMemcpyDtoH_v2)(data.as_mut_ptr().cast(), at as _, data.len()) };
        unsafe { (self.api.cuvidUnmapVideoFrame64)(self.decoder, at) };
        check(r, "copy a picture")?;
        let uv = data.split_off(pitch as usize * self.size.1.next_multiple_of(2));
        Ok(Raw { time: d.timestamp, width: self.size.0, height: self.size.1, pitch: pitch as usize, y: data, uv, full: self.full, m601: self.m601 })
    }
}
