//! Paint what a camera sees of the "Anime Sky" node, for a few settings, without the renderer.
//!
//!     cargo run -p genga-render --example look_at_sky -- <out.png> [width] [only this name]

use genga_core::*;
use genga_kernel::{math::*, shade::ShadeInput};
use genga_render::shaders::evaluate;
use serde_json::json;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let w: usize = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(640);
    let h = w * 9 / 16;
    // name, look up (degrees), opening angle, inputs, sun elevation, sun rotation
    let looks = [
        ("day", 14.0, 65.0, json!({}), 0.7, 2.4),
        ("wide", 30.0, 100.0, json!({"Cloud Amount": 0.6}), 0.9, -0.6),
        ("sunset", 9.0, 65.0, json!({"Zenith Color": [0.1, 0.14, 0.42, 1], "Horizon Color": [1.0, 0.42, 0.18, 1], "Cloud Color": [1.0, 0.62, 0.4, 1], "Cloud Shade Color": [0.36, 0.2, 0.42, 1], "Sun Color": [1.0, 0.75, 0.4, 1], "Ground Color": [0.12, 0.07, 0.12, 1]}), 0.1, 0.25),
        ("night", 25.0, 80.0, json!({"Zenith Color": [0.004, 0.008, 0.035, 1], "Horizon Color": [0.03, 0.07, 0.17, 1], "Cloud Color": [0.09, 0.14, 0.27, 1], "Cloud Shade Color": [0.018, 0.03, 0.08, 1], "Sun Color": [0.75, 0.85, 1.0, 1], "Sun Size": 0.03, "Star Amount": 0.8, "Ground Color": [0.01, 0.015, 0.03, 1]}), 0.65, -0.35),
        ("few", 14.0, 65.0, json!({"Cloud Amount": 0.2, "Cloud Softness": 0.0}), 0.5, 0.3),
        ("above", 70.0, 100.0, json!({"Cloud Amount": 0.65}), 0.8, 0.5),
        ("full above", 60.0, 100.0, json!({"Cloud Amount": 0.95}), 0.8, 2.5),
        ("full", 14.0, 65.0, json!({"Cloud Amount": 1.0, "Cloud Softness": 0.4}), 0.7, 3.6),
    ];
    let looks: Vec<_> = looks.iter().filter(|l| args.get(2).is_none_or(|a| a == l.0)).collect();
    let cols = if looks.len() > 1 { 2 } else { 1 };
    let (pw, ph) = (cols * w, looks.len().div_ceil(cols) * h);
    let mut img = vec![0u8; pw * ph * 3];
    for (k, (name, tilt, angle, inputs, elevation, rotation)) in looks.iter().enumerate() {
        let mut n = Node::new("GengaSkyAnime").unwrap();
        for (s, v) in inputs.as_object().unwrap() {
            n.inputs.insert(s.clone(), serde_json::from_value(v.clone()).unwrap());
        }
        n.props.insert("sun_elevation".into(), json!(elevation));
        n.props.insert("sun_rotation".into(), json!(rotation));
        let mut t = NodeTree::default();
        t.nodes.insert("Sky".into(), n);
        let (tilt, half) = ((*tilt as f32).to_radians(), (*angle as f32 * 0.5).to_radians().tan());
        const AA: usize = 2;
        let points: Vec<ShadeInput> = (0..w * h * AA * AA)
            .map(|i| {
                let (px, py) = ((i % (w * AA)) as f32 + 0.5, (i / (w * AA)) as f32 + 0.5);
                let (x, y) = ((px / (w * AA) as f32 * 2.0 - 1.0) * half, (1.0 - py / (h * AA) as f32 * 2.0) * half * h as f32 / w as f32);
                ShadeInput { generated: v3(x, cos(tilt) - y * sin(tilt), sin(tilt) + y * cos(tilt)).normalize(), ..ShadeInput::NEUTRAL }
            })
            .collect();
        let start = std::time::Instant::now();
        let c = evaluate(&EvalScene::default(), &t, "Sky", "Color", &points).unwrap();
        println!("{name}: {:.0} ns per point on all threads", start.elapsed().as_nanos() as f64 / points.len() as f64);
        for y in 0..h {
            for x in 0..w {
                let at = ((k / cols * h + y) * pw + k % cols * w + x) * 3;
                for i in 0..3 {
                    let sum: f32 = (0..AA * AA).map(|s| c[(y * AA + s / AA) * w * AA + x * AA + s % AA][i].min(1.0)).sum();
                    img[at + i] = (color::linear_to_srgb(sum / (AA * AA) as f32) * 255.0 + 0.5) as u8;
                }
            }
        }
    }
    image::save_buffer(&args[0], &img, pw as u32, ph as u32, image::ExtendedColorType::Rgb8).unwrap();
}
