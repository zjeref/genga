//! Render the scenes of `tools/compare` with Genga and compare them with the pictures Cycles made:
//!
//! `cargo run --release -p genga-render --example compare -- REF_DIR [--device CPU] [--samples N] [--only a,b] [--sheet out.png] [--save DIR] SCENE.json...`
//!
//! One line per scene: mean light of both, the difference in per cent, the same for the middle
//! quarter, and the error of a single pixel. The sheet shows Cycles, Genga and 4 x the difference.

mod common;
use common::*;
use genga_core::*;
use genga_render::{Renderer, View};

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    show_log();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut option = |name: &str| {
        let i = args.iter().position(|a| a == name)?;
        args.remove(i);
        Some(args.remove(i))
    };
    let device = option("--device").map_or(Device::Auto, |d| serde_json::from_value(Json::String(d)).expect("AUTO, OPTIX, CUDA or CPU"));
    let samples = option("--samples").map(|s| s.parse().unwrap());
    let only = option("--only");
    let sheet = option("--sheet");
    let save = option("--save");
    let refs = args.remove(0);

    let mut r = Renderer::new(device)?;
    println!("{}\n{:<16} {:>9} {:>9} {:>8} {:>8} {:>8} {:>7}", r.device_name(), "scene", "cycles", "genga", "mean %", "middle %", "pixel", "ms");
    let mut rows = vec![];
    for file in &args {
        let all: Json = serde_json::from_str(&std::fs::read_to_string(file)?)?;
        for (name, j) in all.as_object().ok_or("a scene file is an object of scenes")? {
            if only.as_ref().is_some_and(|o| !o.split(',').any(|o| o == name)) {
                continue;
            }
            let (scene, w, h) = load(j, samples)?;
            r.sync(&scene)?;
            r.warnings().iter().for_each(|w| println!("  {w}"));
            let f = r.render(&View::of(&scene)?, &scene.scene.render, &mut |_| true)?;
            if let Some(dir) = &save {
                let mut b = vec![];
                b.extend(w.to_le_bytes());
                b.extend(h.to_le_bytes());
                f.color.iter().flatten().for_each(|v| b.extend(v.to_le_bytes()));
                std::fs::write(format!("{dir}/{name}.f32"), b)?;
            }
            let raw = std::fs::read(format!("{refs}/{name}.f32")).map_err(|e| format!("{refs}/{name}.f32: {e}; make it with cycles.py"))?;
            let theirs: Vec<[f32; 4]> = raw[8..].chunks_exact(16).map(|c| std::array::from_fn(|k| f32::from_le_bytes(c[k * 4..k * 4 + 4].try_into().unwrap()))).collect();
            assert_eq!(theirs.len(), f.color.len(), "{name}: other size");
            let mean = |p: &[[f32; 4]], x0: u32, y0: u32, x1: u32, y1: u32| {
                let mut s = [0f64; 4];
                (y0..y1).for_each(|y| (x0..x1).for_each(|x| (0..4).for_each(|k| s[k] += p[(y * w + x) as usize][k] as f64)));
                s.map(|v| v / ((x1 - x0) * (y1 - y0)) as f64)
            };
            let grey = |c: [f64; 4]| (c[0] + c[1] + c[2]) / 3.0;
            let off = |a: f64, b: f64| if a.abs() < 1e-9 && b.abs() < 1e-9 { 0.0 } else { (b / a - 1.0) * 100.0 };
            let (a, b) = (mean(&theirs, 0, 0, w, h), mean(&f.color, 0, 0, w, h));
            let (am, bm) = (mean(&theirs, w * 3 / 8, h * 3 / 8, w * 5 / 8, h * 5 / 8), mean(&f.color, w * 3 / 8, h * 3 / 8, w * 5 / 8, h * 5 / 8));
            let rms = (theirs.iter().zip(&f.color).map(|(a, b)| (0..3).map(|k| (a[k] as f64 - b[k] as f64).powi(2)).sum::<f64>()).sum::<f64>() / (3.0 * theirs.len() as f64)).sqrt();
            let colour: String = if (0..3).any(|k| (off(a[k], b[k]) - off(grey(a), grey(b))).abs() > 0.7) { format!("  rgb {:+.1} {:+.1} {:+.1}", off(a[0], b[0]), off(a[1], b[1]), off(a[2], b[2])) } else { String::new() };
            let alpha = if (a[3] - b[3]).abs() > 1e-3 { format!("  alpha {:.4} {:.4}", a[3], b[3]) } else { String::new() };
            println!("{name:<16} {:>9.5} {:>9.5} {:>+8.2} {:>+8.2} {rms:>8.4} {:>7.0}{colour}{alpha}", grey(a), grey(b), off(grey(a), grey(b)), off(grey(am), grey(bm)), f.stats.trace_ms);
            rows.push((w, h, theirs, f.color));
        }
    }
    if let Some(path) = sheet {
        let across = (rows.len() as f32).sqrt().ceil() as u32;
        let (cw, ch) = (rows.iter().map(|r| r.0).max().unwrap_or(1), rows.iter().map(|r| r.1).max().unwrap_or(1));
        let down = (rows.len() as u32).div_ceil(across);
        let mut img = image::RgbImage::new(across * (cw * 3 + 8), down * (ch + 4));
        let show = |v: f32| (color::linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0 + 0.5) as u8;
        for (k, (w, h, a, b)) in rows.iter().enumerate() {
            let (x0, y0) = (k as u32 % across * (cw * 3 + 8), k as u32 / across * (ch + 4));
            for y in 0..*h {
                for x in 0..*w {
                    let i = (y * w + x) as usize;
                    img.put_pixel(x0 + x, y0 + y, image::Rgb([0, 1, 2].map(|c| show(a[i][c]))));
                    img.put_pixel(x0 + cw + x, y0 + y, image::Rgb([0, 1, 2].map(|c| show(b[i][c]))));
                    img.put_pixel(x0 + 2 * cw + x, y0 + y, image::Rgb([0, 1, 2].map(|c| (128.0 + 4.0 * 128.0 * (b[i][c] - a[i][c])).clamp(0.0, 255.0) as u8)));
                }
            }
        }
        img.save(&path)?;
    }
    Ok(())
}
