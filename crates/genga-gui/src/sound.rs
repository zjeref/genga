//! Sound while the window plays. Pictures follow the clock and so does the sound: it is mixed in
//! pieces by a thread, and the callback of the sound server works out from the clock what comes next.

use crate::app::Playing;
use genga_core::{AnimData, Doc, Strip};
use genga_video::Audio;
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

const RATE: usize = 48000;
/// seconds of film mixed at once
const PIECE: usize = 60;
/// samples until full volume, so that starts and jumps do not click
const RAMP: f32 = 240.0;

#[derive(Default)]
pub struct Player {
    state: Arc<Mutex<State>>,
    speaker: Option<mpsc::Sender<()>>,
    mixer: Option<mpsc::Sender<Order>>,
    key: Option<Key>,
    ordered: Vec<usize>,
}
/// What the mix depends on.
#[derive(PartialEq)]
struct Key {
    range: (f32, f32),
    fps: f32,
    strips: Vec<Strip>,
    animation: AnimData,
    sounds: Vec<(String, usize)>,
}
impl Key {
    fn of(doc: &Doc, range: (f32, f32)) -> Key {
        let s = &doc.scene;
        Key { range, fps: s.fps, strips: s.strips.clone(), animation: s.animation.clone(), sounds: doc.sounds.iter().map(|(n, x)| (n.clone(), Arc::as_ptr(x) as usize)).collect() }
    }
}
struct Order {
    doc: Doc,
    range: (f32, f32),
    version: u64,
    piece: usize,
}
#[derive(Default)]
struct State {
    version: u64,
    pieces: Vec<(u64, usize, Arc<Audio>)>,
    clock: Option<Clock>,
    /// a short bit to hear while the time is dragged: where, and samples left
    bit: Option<(usize, usize)>,
    cursor: usize,
    gain: f32,
    /// seconds between writing a sample and hearing it
    delay: f64,
    /// calls in a row in which nothing was heard
    quiet: usize,
    open: bool,
    trouble: Option<String>,
}
#[derive(Clone, Copy, Debug)]
struct Clock {
    since: Instant,
    /// samples from the start of the range at that time
    from: f64,
    /// length of the range in samples; then it starts again
    len: usize,
}
impl State {
    fn sample(&self, at: usize) -> Option<[f32; 2]> {
        let (k, i) = (at / (PIECE * RATE), at % (PIECE * RATE));
        let a = &self.pieces.iter().filter(|p| p.1 == k).max_by_key(|p| p.0)?.2;
        Some([*a.left.get(i)?, *a.right.get(i)?])
    }
    fn fill(&mut self, now: Instant, out: &mut [[f32; 2]]) {
        if let Some(c) = self.clock {
            let t = now.saturating_duration_since(c.since).as_secs_f64() + self.delay;
            let want = (c.from + t * RATE as f64) as usize % c.len.max(1);
            let off = want.abs_diff(self.cursor);
            // small differences are the jitter of the callbacks
            if off.min(c.len - off.min(c.len)) > RATE / 25 {
                (self.cursor, self.gain) = (want, 0.0);
            }
        } else if let Some((at, _)) = self.bit
            && self.gain == 0.0
        {
            self.cursor = at;
        }
        let mut heard = false;
        for o in out {
            let on = self.clock.is_some() || self.bit.is_some();
            self.gain = (self.gain + (if on { 1.0 } else { -1.0 }) / RAMP).clamp(0.0, 1.0);
            *o = self.sample(self.cursor).unwrap_or_default().map(|x| x * self.gain);
            heard |= self.gain > 0.0;
            self.cursor += 1;
            if let Some(c) = self.clock {
                self.cursor %= c.len.max(1);
            } else if let Some((_, left)) = &mut self.bit {
                *left -= 1;
                if *left == 0 {
                    self.bit = None;
                }
            }
        }
        self.quiet = if heard { 0 } else { self.quiet + 1 };
    }
}

impl Player {
    /// Called for every picture of the window. `playing` is `None` when the time stands still or runs
    /// backwards.
    pub fn follow(&mut self, doc: &Doc, playing: Option<&Playing>, range: (f32, f32)) {
        let Some(p) = playing.filter(|p| !p.backwards && !doc.scene.strips.is_empty()) else {
            if self.key.is_some() {
                self.state.lock().unwrap().clock = None;
            }
            return;
        };
        let per_frame = RATE as f64 / doc.scene.fps.max(1e-3) as f64;
        let len = ((range.1 - range.0 + 1.0) as f64 * per_frame) as usize;
        let from = (p.from_frame - range.0) as f64 * per_frame;
        let at = (from + p.since.elapsed().as_secs_f64() * RATE as f64) as usize % len.max(1);
        self.order(doc, range, at, len);
        let mut s = self.state.lock().unwrap();
        (s.clock, s.bit) = (Some(Clock { since: p.since, from, len }), None);
        drop(s);
        self.wake();
    }
    /// A short bit of the sound at a frame, while the time is dragged.
    pub fn hear(&mut self, doc: &Doc, frame: f32, range: (f32, f32)) {
        if doc.scene.strips.is_empty() || frame < range.0 || frame > range.1 {
            return;
        }
        let per_frame = RATE as f64 / doc.scene.fps.max(1e-3) as f64;
        let at = ((frame - range.0) as f64 * per_frame) as usize;
        self.order(doc, range, at, ((range.1 - range.0 + 1.0) as f64 * per_frame) as usize);
        self.state.lock().unwrap().bit = Some((at, (per_frame as usize).max(RATE / 12)));
        self.wake();
    }
    /// What went wrong, once.
    pub fn trouble(&mut self) -> Option<String> {
        self.key.as_ref()?;
        self.state.lock().unwrap().trouble.take()
    }
    /// Have the pieces around a sample mixed.
    fn order(&mut self, doc: &Doc, range: (f32, f32), at: usize, len: usize) {
        let key = Key::of(doc, range);
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.ordered.clear();
            self.state.lock().unwrap().version += 1;
        }
        let version = self.state.lock().unwrap().version;
        let k = at / (PIECE * RATE);
        let last = len.saturating_sub(1) / (PIECE * RATE);
        let need = [k.min(last), if k >= last { 0 } else { k + 1 }];
        for piece in need {
            if self.ordered.contains(&piece) {
                continue;
            }
            self.ordered.push(piece);
            let state = self.state.clone();
            let mixer = self.mixer.get_or_insert_with(|| {
                let (tx, rx) = mpsc::channel::<Order>();
                std::thread::Builder::new().name("sound mixer".into()).spawn(move || rx.into_iter().for_each(|o| mix(&state, o))).expect("a thread for the sound");
                tx
            });
            let _ = mixer.send(Order { doc: doc.clone(), range, version, piece });
        }
        // two pieces are enough; the others are mixed again when they are needed
        self.ordered.retain(|p| need.contains(p));
    }
    fn wake(&mut self) {
        if self.state.lock().unwrap().open {
            return;
        }
        let state = self.state.clone();
        let speaker = self.speaker.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .name("sound".into())
                .spawn(move || {
                    while rx.recv().is_ok() {
                        if let Err(e) = speak(&state) {
                            state.lock().unwrap().trouble = Some(format!("No sound: {e}"));
                        }
                        // what was asked for meanwhile has been heard; without a server do not try all the time
                        std::thread::sleep(Duration::from_millis(if state.lock().unwrap().trouble.is_some() { 5000 } else { 0 }));
                        while rx.try_recv().is_ok() {}
                        state.lock().unwrap().open = false;
                    }
                })
                .expect("a thread for the sound");
            tx
        });
        self.state.lock().unwrap().open = true;
        let _ = speaker.send(());
    }
}
fn mix(state: &Mutex<State>, o: Order) {
    if state.lock().unwrap().version != o.version {
        return;
    }
    let step = PIECE as f32 * o.doc.scene.fps;
    let a = o.range.0 + o.piece as f32 * step;
    let b = (a + step).min(o.range.1 + 1.0);
    let sound = genga_video::mix(&o.doc, a, b);
    let mut s = state.lock().unwrap();
    match sound {
        Ok(x) => {
            s.pieces.retain(|p| (p.0 == o.version || p.1 != o.piece) && p.1.abs_diff(o.piece) < 3);
            s.pieces.push((o.version, o.piece, Arc::new(x.unwrap_or_default())));
        }
        Err(e) => s.trouble = Some(format!("No sound: {e}")),
    }
}

/// Keep a stream to the sound server open until nothing was heard for a while.
#[cfg(unix)]
fn speak(state: &Arc<Mutex<State>>) -> Result<(), String> {
    use pulseaudio::{AsPlaybackSource, Client, protocol::*};
    let say = |e: pulseaudio::ClientError| e.to_string();
    let client = Client::from_env(c"genga").map_err(|e| format!("the sound server does not answer ({e})"))?;
    // the server keeps this much in stock; the less, the closer the sound follows
    let stock = RATE as u32 * 8 / 12;
    let params = PlaybackStreamParams {
        sample_spec: SampleSpec { format: SampleFormat::Float32Le, channels: 2, sample_rate: RATE as u32 },
        channel_map: ChannelMap::stereo(),
        cvolume: Some(ChannelVolume::norm(2)),
        sink_name: Some(DEFAULT_SINK.to_owned()),
        buffer_attr: stream::BufferAttr { target_length: stock, ..Default::default() },
        flags: stream::StreamFlags { adjust_latency: true, ..Default::default() },
        ..Default::default()
    };
    {
        let mut s = state.lock().unwrap();
        (s.quiet, s.gain, s.delay) = (0, 0.0, stock as f64 / 8.0 / RATE as f64);
    }
    let inner = state.clone();
    let mut frames = vec![];
    let source = move |out: &mut [u8]| {
        let mut s = inner.lock().unwrap();
        if s.clock.is_none() && s.bit.is_none() && s.quiet > 60 {
            return 0;
        }
        frames.resize(out.len() / 8, [0f32; 2]);
        s.fill(Instant::now(), &mut frames);
        let bytes: &[u8] = bytemuck::cast_slice(&frames);
        out[..bytes.len()].copy_from_slice(bytes);
        bytes.len()
    };
    pollster::block_on(async {
        let stream = client.create_playback_stream(params, source.as_playback_source()).await.map_err(say)?;
        loop {
            std::thread::sleep(Duration::from_millis(200));
            let mut s = state.lock().unwrap();
            if s.clock.is_none() && s.bit.is_none() && s.quiet > 60 {
                break;
            }
            drop(s);
            let t = stream.timing_info().await.map_err(say)?;
            let stock = (t.write_offset - t.read_offset).max(0) as f64 / 8.0 / RATE as f64;
            s = state.lock().unwrap();
            // slowly, so that it does not wander with every measurement
            s.delay += (stock + t.sink_usec as f64 * 1e-6 - s.delay).clamp(-0.02, 0.02);
        }
        stream.delete().await.map_err(say)
    })
}
#[cfg(not(unix))]
fn speak(_: &Arc<Mutex<State>>) -> Result<(), String> {
    Err("playing sound in the window is only there on Linux so far".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Sound whose left side counts the samples in thousandths.
    fn counting(len: usize) -> Arc<Audio> {
        Arc::new(Audio { rate: RATE as u32, left: (0..len).map(|i| i as f32).collect(), right: vec![0.0; len] })
    }
    #[test]
    fn the_sound_keeps_time() {
        let len = RATE * 2;
        let start = Instant::now();
        let mut s = State { pieces: vec![(1, 0, counting(len))], clock: Some(Clock { since: start, from: 24000.0, len }), delay: 0.1, ..Default::default() };
        let mut out = vec![[0f32; 2]; 1000];
        s.fill(start, &mut out);
        // half a second into the film, and what is written now is heard a tenth later
        assert_eq!(out[999][0], 24000.0 + 4800.0 + 999.0);
        assert!(out[0][0] < 200.0, "fades in");
        // the next call comes a little late: no jump
        s.fill(start + Duration::from_millis(30), &mut out);
        assert_eq!(out[0][0], 28800.0 + 1000.0);
        // after a long pause it catches up, and goes round at the end of the range
        s.fill(start + Duration::from_millis(1390), &mut out);
        s.fill(start + Duration::from_millis(1411), &mut out);
        assert!(out[999][0] < 2000.0 && out[999][0] > 900.0, "{}", out[999][0]);
        // stopping fades out, then there is silence
        s.clock = None;
        s.fill(start, &mut out);
        assert!(out[0][0] > 0.0 && out[999][0] == 0.0);
        let q = s.quiet;
        s.fill(start, &mut out);
        assert_eq!(s.quiet, q + 1);
    }
    #[test]
    fn a_bit_for_every_frame_dragged() {
        let mut s = State { pieces: vec![(1, 0, counting(RATE))], bit: Some((5000, 700)), ..Default::default() };
        let mut out = vec![[0f32; 2]; 1200];
        s.fill(Instant::now(), &mut out);
        assert_eq!(out[500][0], 5500.0);
        assert!(out[1100][0] == 0.0 && s.bit.is_none());
    }
}
