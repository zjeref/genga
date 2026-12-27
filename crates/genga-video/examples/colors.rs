//! Colour check: writes a film of flat colour fields and smooth ramps, and the same picture as PNG.
//! `cargo run -p genga-video --example colors -- out.mp4 [codec]`

use image::{Rgba, RgbaImage};
use genga_video::*;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let codec = a.get(1).and_then(|c| serde_json::from_value(serde_json::json!(c)).ok());
    let (w, h) = (640u32, 480u32);
    let p = RgbaImage::from_fn(w, h, |x, y| {
        let (i, j) = (x / 80, y / 80);
        let step = [0u8, 64, 128, 255];
        if j < 5 {
            let k = i + j * 8;
            Rgba([step[(k % 4) as usize], step[(k / 4 % 4) as usize], step[(k / 16 % 4) as usize], 255])
        } else {
            let v = (x * 255 / (w - 1)) as u8;
            if y < 440 { Rgba([v, v, v, 255]) } else { Rgba([v, 255 - v, 128, 255]) }
        }
    });
    p.save(format!("{}.png", a[0])).unwrap();
    let mut v = VideoWriter::create_with(&a[0], &VideoOptions { width: w, height: h, fps: 30000.0 / 1001.0, quality: 12 }, None, codec).unwrap();
    println!("{} {:?}", v.encoder_name(), v.notes());
    let t = std::time::Instant::now();
    for _ in 0..30 {
        v.write(&p).unwrap();
    }
    v.finish().unwrap();
    println!("{:.1} fps", 30.0 / t.elapsed().as_secs_f32());
}
