//! Compare Genga's Sky Texture with the skies recorded by `tools/compare/sky.py`.
//!
//!     cargo run -p genga-render --example compare_sky -- <folder> [picture.png]
//!
//! Prints the relative difference per setting: sky (mean per channel, rms) and disc. The picture shows
//! pairs, Blender above Genga.

use genga_core::*;
use genga_kernel::{math::v3, shade::ShadeInput};
use genga_render::shaders::{WorldInfo, evaluate};
use serde_json::Value;
use std::path::Path;

const W: usize = 128;
const H: usize = 64;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = Path::new(&args[0]);
    let cases: Vec<Value> = serde_json::from_slice(&std::fs::read(dir.join("sky.json")).unwrap()).unwrap();
    let want: Vec<f32> = std::fs::read(dir.join("sky.f32")).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    let point = |d: [f32; 3]| ShadeInput { generated: v3(d[0], d[1], d[2]), ..ShadeInput::NEUTRAL };
    let mut points: Vec<ShadeInput> = (0..W * H).map(|i| point(WorldInfo::direction(((i % W) as f32 + 0.5) / W as f32, ((i / W) as f32 + 0.5) / H as f32))).collect();
    let scene = EvalScene::default();
    let mut shown: Vec<(Vec<[f32; 3]>, Vec<[f32; 3]>)> = vec![];
    let mut all = [0f64; 4];
    for (c, w) in cases.iter().zip(want.chunks_exact(W * H * 3 + 6)) {
        let mut n = Node::new("ShaderNodeTexSky").unwrap();
        let mut name = String::new();
        for (k, v) in c.as_object().unwrap() {
            let k = if k == "aerosol_density" { "dust_density" } else { k };
            n.props.insert(k.into(), v.clone());
            name += &match (v.as_f64(), k) {
                (Some(x), "sun_elevation") => format!("sun {:.0}  ", x.to_degrees()),
                (Some(x), "altitude" | "air_density" | "dust_density" | "ozone_density") => format!("{} {x}  ", &k[..3]),
                (Some(_), _) => String::new(),
                _ => format!("{:.8} ", v.as_str().unwrap()),
            };
        }
        let e = c["sun_elevation"].as_f64().unwrap() as f32;
        let mut run = |disc: bool, points: &[ShadeInput]| {
            n.props.insert("sun_disc".into(), disc.into());
            let mut t = NodeTree::default();
            t.nodes.insert("Sky".into(), n.clone());
            evaluate(&scene, &t, "Sky", "Color", points).unwrap()
        };
        let got = run(false, &points);
        points.push(point([0.0, e.cos(), e.sin()]));
        let middle = run(true, &points[W * H..])[0];
        points.pop();
        let (mut mean, mut square, mut count) = ([0f64; 3], [0f64; 3], 0.0);
        let sky = &w[..W * H * 3];
        // the upper half
        for (g, w) in got.iter().zip(sky.chunks_exact(3)).take(W * H / 2) {
            let floor = 0.02 * w[0].max(w[1]).max(w[2]) + 3e-3;
            for i in 0..3 {
                let r = ((g[i] - w[i]) / (w[i] + floor)) as f64;
                mean[i] += r;
                square[i] += r * r;
            }
            count += 1.0;
        }
        let light = |p: &mut dyn Iterator<Item = [f32; 3]>| p.enumerate().map(|(i, c)| (c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722) as f64 * ((i / W) as f64 + 0.5).mul_add(std::f64::consts::PI / H as f64, 0.0).sin()).sum::<f64>();
        let rows: Vec<[f32; 3]> = sky.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
        let total = light(&mut got.iter().copied()) / light(&mut rows.iter().copied()).max(1e-9);
        let rms = square.map(|s| (s / count).sqrt());
        for i in 0..3 {
            all[i] += rms[i];
        }
        all[3] += 1.0;
        let disc = &w[W * H * 3..];
        println!("{name:<60} mean {:>6.3} {:>6.3} {:>6.3}  rms {:.3} {:.3} {:.3}  light {total:.3}  disc {:.4?} want {:.4?}", mean[0] / count, mean[1] / count, mean[2] / count, rms[0], rms[1], rms[2], middle.map(|x| x / 1e4), [disc[0], disc[1], disc[2]].map(|x| x / 1e4));
        shown.push((rows, got));
    }
    println!("average rms {:.3} {:.3} {:.3}", all[0] / all[3], all[1] / all[3], all[2] / all[3]);
    let Some(out) = args.get(1) else { return };
    // the half around the sun, six pairs side by side
    let (cols, half) = (6, W / 2);
    let (pw, ph) = (cols * (half + 2), shown.len().div_ceil(cols) * (H + 4));
    let mut img = vec![40u8; pw * ph * 3];
    for (k, (a, b)) in shown.iter().enumerate() {
        let top = a.iter().map(|c| c[1]).fold(0.0, f32::max).max(1e-6);
        let mean: f32 = a.iter().take(W * H / 2).map(|c| c[1]).sum::<f32>() / (W * H / 2) as f32;
        let k_ = 0.35 / mean.max(top * 0.02);
        for (j, p) in [a, b].iter().enumerate() {
            for y in 0..H / 2 {
                for x in 0..half {
                    // sun rotation 0 = +Y, a quarter from the left
                    let c = p[y * W + x];
                    let at = ((k / cols * (H + 4) + j * (H / 2) + y) * pw + k % cols * (half + 2) + x) * 3;
                    for i in 0..3 {
                        img[at + i] = (color::linear_to_srgb(1.0 - (-c[i] * k_).exp()) * 255.0) as u8;
                    }
                }
            }
        }
    }
    image::save_buffer(out, &img, pw as u32, ph as u32, image::ExtendedColorType::Rgb8).unwrap();
}
