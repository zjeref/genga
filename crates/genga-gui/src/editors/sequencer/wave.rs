//! Sound files as pictures: loudest and quietest value over time, in several sizes, made on other
//! threads and kept as long as the sound stays the same.

use crate::*;
use egui::{Color32, Context, Id, Painter, Pos2, Rect, pos2};
use genga_core::*;
use genga_video::Audio;
use std::{collections::HashMap, path::Path, sync::{Arc, Mutex}};

/// Values per second in the finest size.
const FINE: f32 = 400.0;

pub struct Wave {
    pub seconds: f32,
    /// each size has half as many (low, high) as the one before
    levels: Vec<Vec<[f32; 2]>>,
}
#[derive(Clone)]
pub enum State {
    Loading,
    Ready(Arc<Wave>),
    Failed(String),
}
type Store = Arc<Mutex<HashMap<String, (Arc<Sound>, State)>>>;

/// The sound behind a name; starts loading at the first call.
pub fn wave(ctx: &Context, doc: &Doc, name: &str) -> State {
    let Some(src) = doc.sounds.get(name) else { return State::Failed(format!("there is no sound \"{name}\"")) };
    let store = ctx.data_mut(|d| d.get_temp_mut_or_insert_with(Id::unique("waves"), Store::default).clone());
    let mut s = store.lock().unwrap();
    if let Some((_, state)) = s.get(name).filter(|e| Arc::ptr_eq(&e.0, src)) {
        return state.clone();
    }
    s.insert(name.into(), (src.clone(), State::Loading));
    let (src, dir, name, ctx, store2) = (src.clone(), doc.base_dir(), name.to_string(), ctx.clone(), store.clone());
    rayon::spawn(move || {
        let state = match load(&src, &dir) {
            Ok(a) => State::Ready(Arc::new(Wave::new(&a))),
            Err(e) => State::Failed(e.to_string()),
        };
        if let Some(e) = store2.lock().unwrap().get_mut(&name).filter(|e| Arc::ptr_eq(&e.0, &src)) {
            e.1 = state;
        }
        ctx.request_repaint();
    });
    State::Loading
}
pub fn load(s: &Sound, dir: &Path) -> Result<Audio> {
    let bytes = if s.packed.is_empty() {
        let p = dir.join(&s.filepath);
        std::fs::read(&p).map_err(|e| Error::io(&p, e))?
    } else {
        s.packed.to_vec()
    };
    Audio::decode(&bytes).or_else(|e| wav(&bytes).ok_or(e))
}
/// Plain WAV files, for builds whose `genga_video` has no decoder.
fn wav(b: &[u8]) -> Option<Audio> {
    if b.get(..4)? != b"RIFF" || b.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut kind) = (12, (0u16, 0u16, 0u32, 0u16));
    while at + 8 <= b.len() {
        let size = u32::from_le_bytes(b[at + 4..at + 8].try_into().ok()?) as usize;
        let body = &b[at + 8..(at + 8 + size).min(b.len())];
        let two = |i: usize| Some(u16::from_le_bytes(body.get(i..i + 2)?.try_into().ok()?));
        match &b[at..at + 4] {
            b"fmt " => kind = (two(0)?, two(2)?, u32::from_le_bytes(body.get(4..8)?.try_into().ok()?), two(14)?),
            b"data" => {
                let (_, channels, rate, bits) = kind;
                let step = bits as usize / 8;
                let value = |c: &[u8]| match (kind.0, step) {
                    (3, 4) => f32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                    (_, 1) => c[0] as f32 / 128.0 - 1.0,
                    (_, 2) => i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0,
                    (_, 3) => (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_608.0,
                    _ => i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32 / 2_147_483_648.0,
                };
                if channels == 0 || !(1..=4).contains(&step) || rate == 0 {
                    return None;
                }
                let frame = step * channels as usize;
                let side = |n: usize| body.chunks_exact(frame).map(|f| value(&f[n * step..])).collect();
                return Some(Audio { rate, left: side(0), right: side((channels as usize - 1).min(1)) });
            }
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    None
}

impl Wave {
    pub fn new(a: &Audio) -> Wave {
        let n = (a.rate as f32 / FINE).max(1.0);
        let count = (a.left.len() as f32 / n).ceil() as usize;
        let one = |i: usize| {
            let r = (i as f32 * n) as usize..(((i + 1) as f32 * n) as usize).min(a.left.len());
            r.fold([0.0f32; 2], |m, i| {
                let v = (a.left[i], a.right.get(i).copied().unwrap_or(a.left[i]));
                [m[0].min(v.0).min(v.1), m[1].max(v.0).max(v.1)]
            })
        };
        let mut levels = vec![(0..count).map(one).collect::<Vec<_>>()];
        while levels.last().unwrap().len() > 64 {
            levels.push(levels.last().unwrap().chunks(2).map(|c| [c[0][0].min(c[c.len() - 1][0]), c[0][1].max(c[c.len() - 1][1])]).collect());
        }
        Wave { seconds: a.left.len() as f32 / a.rate.max(1) as f32, levels }
    }
    /// Range of values between two times.
    pub fn range(&self, from: f32, to: f32) -> [f32; 2] {
        let k = ((to - from) * FINE).max(1.0).log2().floor() as usize;
        let k = k.min(self.levels.len() - 1);
        let l = &self.levels[k];
        let step = FINE / (1u32 << k) as f32;
        let a = (from.max(0.0) * step) as usize;
        let b = ((to * step).ceil().max(0.0) as usize).clamp(a + 1, l.len().max(a + 1));
        l.get(a..b.min(l.len())).unwrap_or(&[]).iter().fold([0.0; 2], |m, v| [m[0].min(v[0]), m[1].max(v[1])])
    }
}
/// Draw what plays between the left and right end of `r`. `time(x)`: which second of the file plays at
/// a place on the screen, `gain(x)`: how loud.
pub fn draw(p: &Painter, r: Rect, w: &Wave, time: impl Fn(f32) -> Option<f32>, gain: impl Fn(f32) -> f32, color: Color32) {
    let clip = r.intersect(p.clip_rect());
    if clip.width() < 1.0 || clip.height() < 4.0 {
        return;
    }
    let mut m = egui::Mesh::default();
    let (mid, half) = (r.center().y, r.height() * 0.5 - 1.0);
    let mut x = clip.left().floor();
    let mut before: Option<[Pos2; 2]> = None;
    while x <= clip.right() {
        let now = time(x).filter(|t| (0.0..=w.seconds).contains(t)).map(|t| {
            let to = time(x + 1.0).filter(|u| *u > t).unwrap_or(t + 1.0 / FINE);
            let v = w.range(t, to);
            let g = gain(x);
            [pos2(x, mid - (v[1] * g).clamp(0.0, 1.0) * half - 0.5), pos2(x, mid - (v[0] * g).clamp(-1.0, 0.0) * half + 0.5)]
        });
        if let (Some(a), Some(b)) = (before, now) {
            let i = m.vertices.len() as u32;
            [a[0], a[1], b[0], b[1]].iter().for_each(|q| m.colored_vertex(*q, color));
            m.add_triangle(i, i + 1, i + 2);
            m.add_triangle(i + 1, i + 2, i + 3);
        }
        before = now;
        x += 1.0;
    }
    p.add(m);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn peaks() {
        // one second silence, one second loud
        let left: Vec<f32> = (0..96_000).map(|i| if i < 48_000 { 0.0 } else { (i as f32 * 0.05).sin() * 0.8 }).collect();
        let w = Wave::new(&Audio { rate: 48_000, right: left.clone(), left });
        assert!((w.seconds - 2.0).abs() < 1e-3);
        assert_eq!(w.range(0.1, 0.9), [0.0, 0.0]);
        for (a, b) in [(1.2, 1.21), (1.2, 1.3), (1.05, 1.95)] {
            let v = w.range(a, b);
            assert!((v[1] - 0.8).abs() < 0.01 && (v[0] + 0.8).abs() < 0.01, "{v:?}");
        }
        assert!(w.range(0.0, 2.0)[1] > 0.7);
        assert_eq!(w.range(5.0, 6.0), [0.0, 0.0]);
    }
    #[test]
    fn reads_wav() {
        let mut b = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        b.extend(16u32.to_le_bytes());
        [1u16, 2].iter().for_each(|v| b.extend(v.to_le_bytes()));
        [8000u32, 32000].iter().for_each(|v| b.extend(v.to_le_bytes()));
        [4u16, 16].iter().for_each(|v| b.extend(v.to_le_bytes()));
        b.extend(b"data");
        b.extend(8u32.to_le_bytes());
        [16384i16, -16384, 0, 32767].iter().for_each(|v| b.extend(v.to_le_bytes()));
        let a = wav(&b).unwrap();
        assert_eq!((a.rate, a.left, a.right[0]), (8000, vec![0.5, 0.0], -0.5));
        assert!(wav(b"nothing").is_none());
    }
}
