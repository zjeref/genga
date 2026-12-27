//! Encoder speed: `cargo run --release -p genga-video --example speed_encode -- out.mp4 [frames] [width height] [quality] [codec]`.
//! Draws a moving test picture with a flash and a beep every second (for checking sync).

use image::{Rgba, RgbaImage};
use genga_video::*;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize, d: u32| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (n, w, h) = (num(1, 240), num(2, 1920), num(3, 1080));
    let codec = a.get(5).map(|c| match &**c {
        "hevc" => Codec::Hevc,
        "av1" => Codec::Av1,
        _ => Codec::H264,
    });
    let fps = 24.0;
    // a few pictures, reused, so that drawing them does not count
    let pictures: Vec<RgbaImage> = (0..48u32)
        .map(|f| {
            RgbaImage::from_fn(w, h, |x, y| {
                let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
                let flash = if f % 24 == 0 { 90.0 } else { 0.0 };
                let bars = ((u * 40.0 + f as f32 * 0.1).sin() * (v * 30.0).cos() * 60.0) + 90.0 + flash;
                let noise = ((x * 7919 ^ y * 104729 ^ f * 31).wrapping_mul(2654435761) >> 30) as f32;
                let ball = ((u - 0.5 - 0.3 * (f as f32 * 0.13).cos()).powi(2) * 3.16 + (v - 0.5).powi(2)) < 0.01;
                if ball { Rgba([240, 60, 40, 255]) } else { Rgba([(bars + noise) as u8, (u * 200.0 + flash) as u8, (v * 220.0 + noise) as u8, 255]) }
            })
        })
        .collect();
    let rate = 48000;
    let len = (n as f64 / fps * rate as f64) as usize;
    let beep: Vec<f32> = (0..len).map(|i| if i % rate < 2000 { (i as f32 * 0.13).sin() * 0.5 } else { 0.0 }).collect();
    let sound = Audio { rate: rate as u32, left: beep.clone(), right: beep };
    let t = Instant::now();
    let mut v = VideoWriter::create_with(&a[0], &VideoOptions { width: w, height: h, fps: fps as f32, quality: num(4, 18) }, Some(sound.into()), codec).unwrap();
    let name = v.encoder_name();
    v.notes().iter().for_each(|n| println!("note: {n}"));
    let start = t.elapsed();
    for i in 0..n {
        v.write(&pictures[i as usize % 48]).unwrap();
    }
    v.finish().unwrap();
    let s = t.elapsed().as_secs_f32();
    let s = s - start.as_secs_f32();
    println!("{name}: {n} pictures in {s:.2} s ({:.0} ms to start) = {:.0} fps, {} KB", start.as_secs_f32() * 1e3, n as f32 / s, std::fs::metadata(&a[0]).unwrap().len() / 1024);
}
