//! What is this? A network (CLIP) compares a picture with a list of words.

use crate::{models, net::Net, *};
use image::RgbImage;
use rten_tensor::prelude::*;
use genga_core::*;
use std::sync::Arc;

/// "kind: word, word, ..." on each line.
const WORDS: &str = include_str!("words.txt");
/// What CLIP's text network says to each word, 512 numbers each. Made by `examples/words.rs`.
const VECTORS: &[u8] = include_bytes!("words.bin");
const SIDE: usize = 224;
const LONG: usize = 512;

pub struct Words(Arc<Net>);

/// What something was taken for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Word {
    pub kind: &'static str,
    pub word: &'static str,
    /// 0..1, all words together are 1
    pub sure: f32,
}

impl Words {
    pub fn load() -> Result<Words> {
        models::need(&[models::WORDS])?;
        Ok(Words(Net::load(models::WORDS)?))
    }
    /// What a model is: it is looked at from the front, both sides and halfway between.
    pub fn around(&self, b: &views::Body) -> Result<Vec<Word>> {
        let views: Vec<RgbImage> = [-1.4f32, -0.6, 0.0, 0.6, 1.4].iter().map(|t| {
            let eye = views::Eye::around(b.bounds.center(), vec3(t.sin(), -t.cos(), 0.25), b.bounds.radius(), glam::uvec2(448, 448), 0.4);
            views::draw(b, &eye, [128; 3]).picture
        }).collect();
        self.look(&views)
    }
    /// All words, the best first. Several pictures of the same thing vote together.
    pub fn look(&self, pictures: &[RgbImage]) -> Result<Vec<Word>> {
        let mut sum = vec![0f32; LONG];
        for p in pictures {
            let rect = Rect { min: Vec2::ZERO, max: vec2(p.width() as f32, p.height() as f32) };
            let scale = rect.size().max_element() / SIDE as f32;
            let (mean, dev) = ([122.77, 116.75, 104.09], [68.5, 66.63, 70.32]);
            let part = sample(p, [SIDE, SIDE], |q| rect.center() + (q - SIDE as f32 / 2.0) * scale, 1.0 / scale, [128.0; 3]);
            let data = (0..3).flat_map(|c| part.iter().map(move |p| (p[c] - mean[c]) / dev[c])).collect();
            let v = self.0.run(data, [SIDE, SIDE])?.into_iter().map(|t| t.to_vec()).find(|v| v.len() == LONG).ok_or_else(|| Error::other("the network gave no answer"))?;
            let l = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
            sum.iter_mut().zip(&v).for_each(|(s, x)| *s += x / l);
        }
        let l = sum.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
        let words = WORDS.lines().filter_map(|l| l.split_once(": ")).flat_map(|(k, w)| w.split(", ").map(move |w| (k, w)));
        // 100 = the sharpness that CLIP was trained with
        let score: Vec<f32> = VECTORS.chunks_exact(LONG).map(|v| {
            let n = v.iter().map(|x| (*x as i8 as f32).powi(2)).sum::<f32>().sqrt();
            100.0 * v.iter().zip(&sum).map(|(a, b)| *a as i8 as f32 * b).sum::<f32>() / (n * l)
        }).collect();
        let top = score.iter().fold(f32::MIN, |a, b| a.max(*b));
        let all: f32 = score.iter().map(|s| (s - top).exp()).sum();
        let mut out: Vec<Word> = words.zip(&score).map(|((kind, word), s)| Word { kind, word, sure: (s - top).exp() / all }).collect();
        out.sort_by(|a, b| b.sure.total_cmp(&a.sure));
        Ok(out)
    }
}
