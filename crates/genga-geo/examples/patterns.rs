//! All brush patterns in one picture, lit from the upper left: `cargo run -p genga-geo --example patterns out.png`
use genga_geo::sculpt::{PATTERNS, Pattern};

fn main() {
    let out = std::env::args().nth(1).unwrap_or("patterns.png".into());
    let (n, cols) = (256usize, 7usize);
    let rows = PATTERNS.len().div_ceil(cols);
    let mut img = image::GrayImage::new((n * cols) as u32, (n * rows) as u32);
    for (k, (name, ..)) in PATTERNS.iter().enumerate() {
        let (p, _, _) = Pattern::named(name).unwrap();
        for y in 0..n {
            for x in 0..n {
                let h = |dx: f32, dy: f32| p.at((x as f32 + 0.5 + dx) / n as f32, 1.0 - (y as f32 + 0.5 + dy) / n as f32);
                let (gx, gy) = ((h(1.0, 0.0) - h(-1.0, 0.0)) * 8.0, (h(0.0, 1.0) - h(0.0, -1.0)) * 8.0);
                let l = (0.72 + (gx + gy) * 0.5) / (1.0 + gx * gx + gy * gy).sqrt();
                img.put_pixel((k % cols * n + x) as u32, (k / cols * n + y) as u32, image::Luma([(l.clamp(0.0, 1.0) * 255.0) as u8]));
            }
        }
    }
    img.save(out).unwrap();
}
