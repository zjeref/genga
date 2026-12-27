//! The video encoder on NVIDIA graphics cards.

use crate::{Codec, Encoder, Packet, color};
use image::RgbaImage;
use mini_cuda::ContextScope;
use mini_nvcodec::{guids::*, nvenc_sys::*, nvenc_ver::NvencApiVersion, try_init_nvenc, NvencApi};
use std::{
    collections::VecDeque,
    ffi::c_void,
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{self, RecvTimeoutError, TrySendError},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

type Res<T> = std::result::Result<T, String>;

/// Longest wait for the driver. Under WSL one of its calls sometimes never returns when several
/// programs use the card; the thread that made it is left behind then.
const PATIENCE: Duration = Duration::from_secs(20);
/// The encoder broke in the middle of a film: in this program the next ones use another at once.
static LOST: AtomicBool = AtomicBool::new(false);
/// How the message about it starts.
pub const GAVE_UP: &str = "the video encoder of the graphics card gave up";

fn lost(why: &str) -> String {
    LOST.store(true, Relaxed);
    format!("{GAVE_UP} ({why}); try again, the film is then encoded without it")
}
/// The result of `f`, or nothing when it does not come in time.
fn answer<T: Send + 'static>(limit: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(f()).ok());
    rx.recv_timeout(limit).ok()
}

/// Pictures go in in order, packets come out in decoding order. A call to the driver costs 2 to 4 ms
/// whatever the size of the picture (much of it waiting), so the work is spread over three threads:
/// the caller converts colours, one thread hands pictures in, one fetches the packets.
pub struct Nvenc {
    size: (u32, u32),
    pictures: Option<mpsc::SyncSender<Vec<u8>>>,
    used: mpsc::Receiver<Vec<u8>>,
    packets: mpsc::Receiver<Res<Packet>>,
    threads: Vec<JoinHandle<()>>,
}

/// One encoding session of the driver.
struct Session {
    api: &'static NvencApi,
    v: NvencApiVersion,
    enc: *mut c_void,
    codec: Codec,
    /// size of the input surfaces
    surface: (u32, u32),
    slots: Vec<(NV_ENC_INPUT_PTR, NV_ENC_OUTPUT_PTR)>,
    /// pictures the encoder wants to see before the first packet can be fetched
    delay: usize,
    /// parameter sets (Annex B) or AV1 sequence header; goes out with the first packet
    header: Vec<u8>,
}
// SAFETY: the driver allows one thread to hand pictures in while another fetches packets; a slot
// belongs to one of them at a time
unsafe impl Send for Session {}
unsafe impl Sync for Session {}

/// Pictures encoded at the same time.
const DEPTH: usize = 6;
const LOOKAHEAD: u32 = 16;

fn zero<T>() -> T {
    // SAFETY: only used for the plain C structs of the NVENC interface, where zero means "not set"
    unsafe { std::mem::zeroed() }
}

impl Session {
    fn new(codec: Codec, width: u32, height: u32, (num, den): (u32, u32), quality: u32) -> Res<Session> {
        let api = try_init_nvenc().ok_or("no NVENC driver library")?;
        let scope = ContextScope::primary(0).map_err(|e| e.to_string())?;
        let v = api.created_with;
        let mut open: NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS = zero();
        open.version = v.open_encode_session_ex_params_ver();
        open.deviceType = NV_ENC_DEVICE_TYPE::CUDA;
        open.device = scope.context().cast();
        open.apiVersion = v.nvencapi_version();
        let mut enc = null_mut();
        let status = unsafe { (api.nvEncOpenEncodeSessionEx)(&mut open, &mut enc) };
        // from here on `Drop` closes the session, also after an error
        let mut s = Session { api, v, enc, codec, surface: ((width + 31) & !31, (height + 31) & !31), slots: vec![], delay: 0, header: vec![] };
        s.check(status, "open a session")?;
        s.start(width, height, num, den, quality)?;
        Ok(s)
    }
    fn check(&self, s: NVENCSTATUS, what: &str) -> Res<()> {
        if s == NVENCSTATUS::SUCCESS {
            return Ok(());
        }
        let detail = if self.enc.is_null() {
            String::new()
        } else {
            let p = unsafe { (self.api.nvEncGetLastErrorString)(self.enc) };
            if p.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned() }
        };
        Err(format!("NVENC could not {what} ({s:?}{}{detail})", if detail.is_empty() { "" } else { ": " }))
    }
    fn cap(&self, guid: GUID, c: NV_ENC_CAPS) -> i32 {
        let (mut p, mut out): (NV_ENC_CAPS_PARAM, i32) = (zero(), 0);
        p.version = self.v.caps_param_ver();
        p.capsToQuery = c;
        let s = unsafe { (self.api.nvEncGetEncodeCaps)(self.enc, guid, &mut p, &mut out) };
        if s == NVENCSTATUS::SUCCESS { out } else { 0 }
    }
    fn start(&mut self, width: u32, height: u32, num: u32, den: u32, quality: u32) -> Res<()> {
        let guid = match self.codec {
            Codec::H264 => NV_ENC_CODEC_H264_GUID,
            Codec::Hevc => NV_ENC_CODEC_HEVC_GUID,
            Codec::Av1 => NV_ENC_CODEC_AV1_GUID,
        };
        let (mut n, mut guids) = (0, [NV_ENC_CODEC_H264_GUID; 16]);
        self.check(unsafe { (self.api.nvEncGetEncodeGUIDs)(self.enc, guids.as_mut_ptr(), 16, &mut n) }, "list its codecs")?;
        if !guids[..n as usize].contains(&guid) {
            return Err(format!("this graphics card has no {} encoder", self.codec.label()));
        }
        let (max_w, max_h) = (self.cap(guid, NV_ENC_CAPS::WIDTH_MAX) as u32, self.cap(guid, NV_ENC_CAPS::HEIGHT_MAX) as u32);
        let (min_w, min_h) = (self.cap(guid, NV_ENC_CAPS::WIDTH_MIN) as u32, self.cap(guid, NV_ENC_CAPS::HEIGHT_MIN) as u32);
        if width > max_w || height > max_h || width < min_w || height < min_h {
            return Err(format!("the graphics card encodes {} from {min_w}x{min_h} to {max_w}x{max_h}, not {width}x{height}", self.codec.label()));
        }
        let mut preset: NV_ENC_PRESET_CONFIG = zero();
        preset.version = self.v.preset_config_ver();
        preset.presetCfg.version = self.v.config_ver();
        let e = |k: &str, d: u32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        let (speed, tuning) = ([NV_ENC_PRESET_P1_GUID, NV_ENC_PRESET_P2_GUID, NV_ENC_PRESET_P3_GUID, NV_ENC_PRESET_P4_GUID, NV_ENC_PRESET_P5_GUID, NV_ENC_PRESET_P6_GUID, NV_ENC_PRESET_P7_GUID][e("P", 5) as usize - 1], NV_ENC_TUNING_INFO::HIGH_QUALITY);
        self.check(unsafe { (self.api.nvEncGetEncodePresetConfigEx)(self.enc, guid, speed, tuning, &mut preset) }, "read its preset")?;

        let mut c = preset.presetCfg;
        c.version = self.v.config_ver();
        let b = self.cap(guid, NV_ENC_CAPS::NUM_MAX_BFRAMES).clamp(0, e("BF", 3) as i32);
        let look = self.cap(guid, NV_ENC_CAPS::SUPPORT_LOOKAHEAD) != 0 && e("LOOK", 1) == 1;
        let gop = (num as f64 / den as f64 * 2.0).round().max(1.0) as u32;
        c.gopLength = gop;
        c.frameIntervalP = b + 1;
        let r = &mut c.rcParams;
        r.version = self.v.rc_params_ver();
        r.rateControlMode = NV_ENC_PARAMS_RC_MODE::VBR;
        (r.averageBitRate, r.maxBitRate, r.vbvBufferSize) = (e("AVG", 0), e("MAX", 0), 0);
        r.targetQuality = quality as u8;
        r.multiPass = NV_ENC_MULTI_PASS(e("PASS", 1) as _);
        r.set_enableAQ(1);
        r.set_aqStrength(0);
        r.set_enableTemporalAQ((e("TAQ", 1) == 1 && self.cap(guid, NV_ENC_CAPS::SUPPORT_TEMPORAL_AQ) != 0) as u32);
        r.set_enableLookahead(look as u32);
        r.lookaheadDepth = if look { LOOKAHEAD as u16 } else { 0 };
        let refs = self.cap(guid, NV_ENC_CAPS::SUPPORT_BFRAME_REF_MODE);
        let b_ref = if refs & 2 != 0 { NV_ENC_BFRAME_REF_MODE::MIDDLE } else { NV_ENC_BFRAME_REF_MODE(0) };
        let vui = |v: &mut NV_ENC_CONFIG_H264_VUI_PARAMETERS| {
            v.videoSignalTypePresentFlag = 1;
            v.videoFormat = NV_ENC_VUI_VIDEO_FORMAT::UNSPECIFIED;
            v.videoFullRangeFlag = 0;
            v.colourDescriptionPresentFlag = 1;
            v.colourPrimaries = NV_ENC_VUI_COLOR_PRIMARIES::BT709;
            v.transferCharacteristics = NV_ENC_VUI_TRANSFER_CHARACTERISTIC::BT709;
            v.colourMatrix = NV_ENC_VUI_MATRIX_COEFFS::BT709;
        };
        // SAFETY: the union member that belongs to the codec
        unsafe {
            match self.codec {
                Codec::H264 => {
                    c.profileGUID = NV_ENC_H264_PROFILE_HIGH_GUID;
                    let h = &mut c.encodeCodecConfig.h264Config;
                    h.idrPeriod = gop;
                    h.chromaFormatIDC = 1;
                    h.entropyCodingMode = NV_ENC_H264_ENTROPY_CODING_MODE::CABAC;
                    h.adaptiveTransformMode = NV_ENC_H264_ADAPTIVE_TRANSFORM_MODE::ENABLE;
                    h.useBFramesAsRef = b_ref;
                    h.set_repeatSPSPPS(0);
                    vui(&mut h.h264VUIParameters);
                }
                Codec::Hevc => {
                    c.profileGUID = NV_ENC_HEVC_PROFILE_MAIN_GUID;
                    let h = &mut c.encodeCodecConfig.hevcConfig;
                    h.idrPeriod = gop;
                    h.set_chromaFormatIDC(1);
                    h.useBFramesAsRef = b_ref;
                    h.set_repeatSPSPPS(0);
                    vui(&mut h.hevcVUIParameters);
                }
                Codec::Av1 => {
                    c.profileGUID = NV_ENC_AV1_PROFILE_MAIN_GUID;
                    let a = &mut c.encodeCodecConfig.av1Config;
                    a.idrPeriod = gop;
                    a.set_chromaFormatIDC(1);
                    a.colorPrimaries = NV_ENC_VUI_COLOR_PRIMARIES::BT709;
                    a.transferCharacteristics = NV_ENC_VUI_TRANSFER_CHARACTERISTIC::BT709;
                    a.matrixCoefficients = NV_ENC_VUI_MATRIX_COEFFS::BT709;
                    a.colorRange = 0;
                    a.chromaSamplePosition = 1;
                    a.useBFramesAsRef = b_ref;
                }
            }
        }
        let mut i: NV_ENC_INITIALIZE_PARAMS = zero();
        i.version = self.v.initialize_params_ver();
        (i.encodeGUID, i.presetGUID, i.tuningInfo) = (guid, speed, tuning);
        (i.encodeWidth, i.encodeHeight, i.darWidth, i.darHeight) = (width, height, width, height);
        (i.frameRateNum, i.frameRateDen) = (num, den);
        i.enablePTD = 1;
        i.encodeConfig = &mut c;
        self.check(unsafe { (self.api.nvEncInitializeEncoder)(self.enc, &mut i) }, &format!("start a {width}x{height} {} film", self.codec.label()))?;

        self.delay = b as usize + if look { LOOKAHEAD as usize } else { 0 } + 4;
        for k in 0..self.delay + DEPTH {
            let mut a: NV_ENC_CREATE_INPUT_BUFFER = zero();
            a.version = self.v.create_input_buffer_ver();
            (a.width, a.height) = self.surface;
            a.bufferFmt = NV_ENC_BUFFER_FORMAT::NV12;
            self.check(unsafe { (self.api.nvEncCreateInputBuffer)(self.enc, &mut a) }, "make an input buffer")?;
            self.slots.push((a.inputBuffer, null_mut()));
            let mut o: NV_ENC_CREATE_BITSTREAM_BUFFER = zero();
            o.version = self.v.create_bitstream_buffer_ver();
            self.check(unsafe { (self.api.nvEncCreateBitstreamBuffer)(self.enc, &mut o) }, "make an output buffer")?;
            self.slots[k].1 = o.bitstreamBuffer;
        }
        let (mut buf, mut len) = (vec![0u8; 1024], 0u32);
        let mut p: NV_ENC_SEQUENCE_PARAM_PAYLOAD = zero();
        p.version = self.v.sequence_param_payload_ver();
        p.inBufferSize = buf.len() as u32;
        p.spsppsBuffer = buf.as_mut_ptr().cast();
        p.outSPSPPSPayloadSize = &mut len;
        self.check(unsafe { (self.api.nvEncGetSequenceParams)(self.enc, &mut p) }, "write its header")?;
        buf.truncate(len as usize);
        self.header = buf;
        Ok(())
    }

    /// Copy a picture (NV12, rows as wide as the picture) into a slot and hand it in.
    fn submit(&self, k: usize, number: u64, (w, h): (usize, usize), picture: &[u8]) -> Res<()> {
        let (input, output) = self.slots[k];
        let mut l: NV_ENC_LOCK_INPUT_BUFFER = zero();
        l.version = self.v.lock_input_buffer_ver();
        l.inputBuffer = input;
        self.check(unsafe { (self.api.nvEncLockInputBuffer)(self.enc, &mut l) }, "open an input buffer")?;
        let (pitch, rows) = (l.pitch as usize, self.surface.1 as usize);
        // SAFETY: the driver maps pitch * rows * 3/2 bytes for NV12 until the unlock below
        let all = unsafe { std::slice::from_raw_parts_mut(l.bufferDataPtr.cast::<u8>(), pitch * rows * 3 / 2) };
        let (y, uv) = all.split_at_mut(pitch * rows);
        for (d, s) in y.chunks_mut(pitch).zip(picture[..w * h].chunks(w)).chain(uv.chunks_mut(pitch).zip(picture[w * h..].chunks(w))) {
            d[..w].copy_from_slice(s);
        }
        self.check(unsafe { (self.api.nvEncUnlockInputBuffer)(self.enc, input) }, "close an input buffer")?;

        let mut p: NV_ENC_PIC_PARAMS = zero();
        p.version = self.v.pic_params_ver();
        (p.inputWidth, p.inputHeight, p.inputPitch) = (self.surface.0, self.surface.1, l.pitch);
        p.inputBuffer = input;
        p.outputBitstream = output;
        p.bufferFmt = NV_ENC_BUFFER_FORMAT::NV12;
        p.pictureStruct = NV_ENC_PIC_STRUCT::FRAME;
        p.frameIdx = number as u32;
        p.inputTimeStamp = number;
        p.inputDuration = 1;
        match unsafe { (self.api.nvEncEncodePicture)(self.enc, &mut p) } {
            NVENCSTATUS::ERR_NEED_MORE_INPUT => Ok(()),
            s => self.check(s, "encode a picture"),
        }
    }
    /// Tell the encoder that no more pictures follow.
    fn end(&self) -> Res<()> {
        let mut p: NV_ENC_PIC_PARAMS = zero();
        p.version = self.v.pic_params_ver();
        p.encodePicFlags = NV_ENC_PIC_FLAG_EOS;
        self.check(unsafe { (self.api.nvEncEncodePicture)(self.enc, &mut p) }, "finish the film")
    }
    /// Wait for the packet of a slot.
    fn fetch(&self, k: usize) -> Res<Packet> {
        let mut l: NV_ENC_LOCK_BITSTREAM = zero();
        l.version = self.v.lock_bitstream_ver();
        l.outputBitstream = self.slots[k].1;
        self.check(unsafe { (self.api.nvEncLockBitstream)(self.enc, &mut l) }, "finish a picture")?;
        // SAFETY: valid until the unlock
        let data = unsafe { std::slice::from_raw_parts(l.bitstreamBufferPtr.cast::<u8>(), l.bitstreamSizeInBytes as usize) }.to_vec();
        self.check(unsafe { (self.api.nvEncUnlockBitstream)(self.enc, self.slots[k].1) }, "return a buffer")?;
        Ok(Packet { data, key: l.pictureType == NV_ENC_PIC_TYPE::IDR, order: l.outputTimeStamp as u32 })
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if self.enc.is_null() {
            return;
        }
        let _scope = ContextScope::primary(0);
        // SAFETY: nothing uses the session or its buffers after this
        unsafe {
            for (i, o) in &self.slots {
                (self.api.nvEncDestroyInputBuffer)(self.enc, *i);
                if !o.is_null() {
                    (self.api.nvEncDestroyBitstreamBuffer)(self.enc, *o);
                }
            }
            (self.api.nvEncDestroyEncoder)(self.enc);
        }
    }
}

impl Nvenc {
    pub fn new(codec: Codec, width: u32, height: u32, rate: (u32, u32), quality: u32) -> Res<Nvenc> {
        if LOST.load(Relaxed) {
            return Err(format!("{GAVE_UP} before"));
        }
        let s = Arc::new(answer(PATIENCE, move || Session::new(codec, width, height, rate, quality)).unwrap_or_else(|| Err(lost("no answer")))?);
        let (pictures, pictures_rx) = mpsc::sync_channel::<Vec<u8>>(2);
        let (used_tx, used) = mpsc::channel();
        let (packets_tx, packets) = mpsc::channel();
        let (ready_tx, ready) = mpsc::channel::<usize>();
        let (free_tx, free) = mpsc::channel::<usize>();
        (0..s.slots.len()).for_each(|k| free_tx.send(k).unwrap());

        let (session, errors, size) = (s.clone(), packets_tx.clone(), (width as usize, height as usize));
        let hand_in = move || {
            let mut inside = VecDeque::new();
            let mut work = || -> Res<()> {
                let _scope = ContextScope::primary(0).map_err(|e| e.to_string())?;
                let mut result = Ok(());
                for (number, p) in pictures_rx.iter().enumerate() {
                    // the other thread stopped with an error of its own
                    let Ok(k) = free.recv() else { break };
                    result = session.submit(k, number as u64, size, &p);
                    if result.is_err() {
                        break;
                    }
                    used_tx.send(p).ok();
                    inside.push_back(k);
                    if inside.len() > session.delay {
                        ready_tx.send(inside.pop_front().unwrap()).ok();
                    }
                }
                // also after an error: the card may still write into the buffers
                if !inside.is_empty() {
                    result = result.and(session.end());
                    inside.drain(..).for_each(|k| ready_tx.send(k).unwrap_or(()));
                }
                result
            };
            if let Err(e) = work() {
                errors.send(Err(e)).ok();
            }
        };
        let fetch = move || {
            let _scope = ContextScope::primary(0);
            let mut header = s.header.clone();
            for k in ready {
                let r = s.fetch(k).map(|mut p| {
                    if !header.is_empty() {
                        p.data.splice(..0, std::mem::take(&mut header));
                    }
                    p
                });
                let stop = r.is_err();
                packets_tx.send(r).ok();
                if stop {
                    break;
                }
                free_tx.send(k).ok();
            }
        };
        let threads = vec![std::thread::spawn(hand_in), std::thread::spawn(fetch)];
        Ok(Nvenc { size: (width, height), pictures: Some(pictures), used, packets, threads })
    }
}
impl Encoder for Nvenc {
    fn encode(&mut self, picture: &RgbaImage, out: &mut Vec<Packet>) -> Res<()> {
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        let mut b = self.used.try_recv().unwrap_or_default();
        b.resize(w * h * 3 / 2, 0);
        let (y, uv) = b.split_at_mut(w * h);
        color::to_nv12(picture, color::Nv12 { y, y_stride: w, uv, uv_stride: w });
        let start = Instant::now();
        let sent = loop {
            match self.pictures.as_ref().map(|p| p.try_send(b)) {
                Some(Ok(())) => break true,
                Some(Err(TrySendError::Full(x))) if start.elapsed() < PATIENCE => b = x,
                Some(Err(TrySendError::Full(_))) => return Err(lost("no answer")),
                _ => break false,
            }
            std::thread::sleep(Duration::from_micros(200));
        };
        for p in self.packets.try_iter() {
            out.push(p.map_err(|e| lost(&e))?);
        }
        if sent { Ok(()) } else { self.finish(out).and(Err(lost("it stopped"))) }
    }
    fn finish(&mut self, out: &mut Vec<Packet>) -> Res<()> {
        self.pictures = None;
        loop {
            match self.packets.recv_timeout(PATIENCE) {
                Ok(p) => out.push(p.map_err(|e| lost(&e))?),
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => return Err(lost("no answer")),
            }
        }
    }
}
impl Drop for Nvenc {
    fn drop(&mut self) {
        self.pictures = None;
        let start = Instant::now();
        // the caller may delete the file next, so wait for them; but not for ever
        while self.threads.iter().any(|t| !t.is_finished()) && start.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_driver_that_never_answers() {
        let start = Instant::now();
        assert_eq!(answer(Duration::from_secs(5), || 7), Some(7));
        assert_eq!(answer(Duration::from_millis(50), || std::thread::sleep(Duration::from_secs(4))), None);
        assert!(start.elapsed() < Duration::from_secs(3));
    }
}
