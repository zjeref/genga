//! Speed and film quality of the renderer.
//!
//! `cargo run --release -p genga-render --example shots -- speed [--device CUDA] [--engine FAST] [--samples 16] [--size 1920x1080] [--only room] [--log 1]`
//! prints milliseconds and rays per second for three scenes.
//!
//! `... -- film OUT_DIR [--samples 16] [--frames 12] [--truth 1024] [--size 960x540]` renders a moving shot
//! noisy, denoised frame by frame, and denoised with the help of the last frame, and compares each with
//! a clean one: `error` per frame, and `flicker`, what changes from frame to frame but should not.

use genga_core::*;
use genga_render::{Renderer, View, post};
use std::{sync::Arc, time::Instant};

fn material(rgb: [f32; 3], inputs: &[(&str, serde_json::Value)]) -> Material {
    let mut m = Material::simple(rgb, 0.0, 0.5);
    let n = &mut m.node_tree.nodes["Principled BSDF"];
    for (k, v) in inputs {
        n.set_input(k, v).unwrap();
    }
    m
}
/// Colour from a texture node.
fn textured(texture: &str, output: &str, inputs: &[(&str, serde_json::Value)], roughness: f32) -> Material {
    let mut m = Material::simple([0.8; 3], 0.0, roughness);
    let mut n = Node::new(texture).unwrap();
    for (k, v) in inputs {
        n.set_input(k, v).unwrap();
    }
    let t = &mut m.node_tree;
    let name = t.add(n);
    t.link(&name, output, "Principled BSDF", "Base Color").unwrap();
    m
}

struct Shot {
    scene: EvalScene,
    before: Vec<Affine3A>,
}
impl Shot {
    fn new(eye: Vec3, target: Vec3, lens: f32) -> Shot {
        let t = Affine3A::from_rotation_translation(look_rotation(target - eye), eye);
        let mut scene = EvalScene { camera: Some(EvalCamera { object: "Camera".into(), camera: Arc::new(Camera { lens, ..Default::default() }), transform: t, prev_transform: t, focus_distance: 5.0 }), ..Default::default() };
        scene.world = Some(Arc::new(World { node_tree: NodeTree::world_color([0.5, 0.7, 1.0], 0.3), ..Default::default() }));
        Shot { scene, before: vec![] }
    }
    fn add(&mut self, mesh: &Arc<RenderMesh>, material: &str, t: Affine3A) {
        let n = self.scene.instances.len();
        self.scene.instances.push(EvalInstance {
            object: format!("Object {n}").into(), mesh: mesh.clone(), transform: t, prev_transform: t, prev_mesh: None, materials: vec![Some(material.to_string())].into(), visibility: Visibility::ALL, color: [1.0; 4],
            random: (n as f32 * 0.618).fract(), pass_index: 0, display_type: DisplayType::default(), particle_age: -1.0,
        });
    }
    fn light(&mut self, kind: LightKind, energy: f32, size: f32, at: Vec3, target: Vec3) {
        let l = Light { energy, size, size_y: size, shadow_soft_size: size * 0.5, color: [1.0, 0.93, 0.85], ..Light::new(kind) };
        self.scene.lights.push(EvalLight { object: format!("Light {}", self.scene.lights.len()).into(), light: Arc::new(l), transform: Affine3A::from_rotation_translation(look_rotation(target - at), at) });
    }
}
fn mesh(p: Primitive, smooth: bool) -> Arc<RenderMesh> {
    let mut m = p.build();
    m.set_smooth(smooth);
    Arc::new(RenderMesh::from_mesh(&m))
}
fn named(p: &str, smooth: bool) -> Arc<RenderMesh> {
    mesh(Primitive::from_name(p).unwrap(), smooth)
}
fn at(p: Vec3, scale: f32, turn: f32) -> Affine3A {
    Affine3A::from_scale_rotation_translation(Vec3::splat(scale), Quat::from_rotation_z(turn), p)
}

/// A room with one of everything, moving a little with every frame.
fn room(frame: f32, meshes: &[Arc<RenderMesh>]) -> EvalScene {
    let [plane, cube, ball, torus, monkey] = meshes else { unreachable!() };
    let eye = |f: f32| vec3(5.2 - 0.05 * f, -5.6 + 0.02 * f, 2.6);
    let look = |f: f32| Affine3A::from_rotation_translation(look_rotation(vec3(0.0, 0.4, 0.9) - eye(f)), eye(f));
    let mut s = Shot::new(eye(frame), vec3(0.0, 0.4, 0.9), 35.0);
    let c = s.scene.camera.as_mut().unwrap();
    (c.transform, c.prev_transform) = (look(frame), look(frame - 1.0));
    let place = |f: f32| {
        let spin = f * 0.06;
        vec![
            (plane, "floor", at(Vec3::ZERO, 6.0, 0.0)),
            (plane, "wall", Affine3A::from_scale_rotation_translation(Vec3::splat(6.0), Quat::from_rotation_x(1.5708), vec3(0.0, 4.0, 3.0))),
            (plane, "red", Affine3A::from_scale_rotation_translation(Vec3::splat(6.0), Quat::from_rotation_y(1.5708), vec3(-4.0, 0.0, 3.0))),
            (ball, "glass", at(vec3(1.7, -1.0, 0.7), 0.7, 0.0)),
            (torus, "gold", Affine3A::from_scale_rotation_translation(Vec3::splat(0.7), Quat::from_rotation_z(spin) * Quat::from_rotation_x(1.2), vec3(-0.4, -1.6, 0.8))),
            (monkey, "skin", at(vec3(0.0, 0.6, 1.0), 1.0, 0.5 + spin * 0.5)),
            (ball, "metal", at(vec3(2.4, 1.2, 0.8), 0.8, 0.0)),
            (cube, "wood", at(vec3(-2.2, 1.6, 0.8), 0.8, 0.4)),
            (monkey, "plastic", at(vec3(-2.2, 1.6 + 0.02 * f, 2.35), 0.7, 0.9 - spin)),
            (ball, "lamp", at(vec3(-1.9, -0.8, 0.25), 0.25, 0.0)),
            (cube, "noise", at(vec3(0.9 + 0.03 * f, 2.4, 0.5), 0.5, spin)),
        ]
    };
    for (m, name, t) in place(frame) {
        s.add(m, name, t);
    }
    s.before = place(frame - 1.0).into_iter().map(|p| p.2).collect();
    for (i, b) in s.scene.instances.iter_mut().zip(&s.before) {
        i.prev_transform = *b;
    }
    s.light(LightKind::Area, 400.0, 1.6, vec3(3.0, -2.0, 5.5), vec3(0.0, 0.0, 0.5));
    s.light(LightKind::Point, 60.0, 0.2, vec3(-3.0, -3.0, 3.0), Vec3::ZERO);
    let j = |v: f64| serde_json::json!(v);
    for (name, m) in [
        ("floor", textured("ShaderNodeTexChecker", "Color", &[("Color1", serde_json::json!([0.8, 0.75, 0.65, 1])), ("Color2", serde_json::json!([0.12, 0.13, 0.16, 1])), ("Scale", j(9.0))], 0.25)),
        ("wall", material([0.75, 0.76, 0.72], &[])),
        ("red", material([0.7, 0.12, 0.08], &[])),
        ("glass", material([1.0; 3], &[("Transmission Weight", j(1.0)), ("Roughness", j(0.0))])),
        ("gold", material([1.0, 0.7, 0.3], &[("Metallic", j(1.0)), ("Roughness", j(0.2))])),
        ("metal", material([0.9, 0.9, 0.92], &[("Metallic", j(1.0)), ("Roughness", j(0.05))])),
        ("skin", material([0.85, 0.5, 0.4], &[("Subsurface Weight", j(1.0)), ("Subsurface Scale", j(0.1))])),
        ("plastic", material([0.1, 0.35, 0.8], &[("Roughness", j(0.3)), ("Coat Weight", j(1.0))])),
        ("wood", textured("ShaderNodeTexWave", "Color", &[("Scale", j(3.0)), ("Distortion", j(6.0))], 0.5)),
        ("noise", textured("ShaderNodeTexNoise", "Color", &[("Scale", j(12.0)), ("Detail", j(8.0))], 0.6)),
        ("lamp", material([1.0; 3], &[("Emission Color", serde_json::json!([1.0, 0.45, 0.15, 1])), ("Emission Strength", j(25.0))])),
    ] {
        s.scene.materials.insert(name.into(), Arc::new(m));
    }
    (s.scene.frame, s.scene.time) = (frame, frame / 24.0);
    s.scene
}
fn room_meshes() -> Vec<Arc<RenderMesh>> {
    let ball = mesh(Primitive::UvSphere { segments: 96, rings: 48, radius: 1.0 }, true);
    vec![named("plane", false), named("cube", false), ball, named("torus", true), named("monkey", true)]
}
fn big_mesh() -> EvalScene {
    let mut m = Primitive::UvSphere { segments: 1000, rings: 500, radius: 1.0 }.build();
    m.set_smooth(true);
    let mut r = RenderMesh::from_mesh(&m);
    r.positions.make_mut().iter_mut().for_each(|p| *p *= 1.0 + 0.06 * (p.y.atan2(p.x) * 24.0).sin() * (p.z * 18.0).sin());
    let mut s = Shot::new(vec3(0.0, -3.2, 1.0), Vec3::ZERO, 50.0);
    s.add(&Arc::new(r), "a", Affine3A::IDENTITY);
    s.add(&named("plane", false), "b", at(vec3(0.0, 0.0, -1.1), 20.0, 0.0));
    s.light(LightKind::Sun, 3.0, 0.02, vec3(3.0, -2.0, 5.0), Vec3::ZERO);
    s.scene.materials.insert("a".into(), Arc::new(material([0.8, 0.5, 0.3], &[])));
    s.scene.materials.insert("b".into(), Arc::new(material([0.5; 3], &[])));
    s.scene
}
fn many() -> EvalScene {
    let mut s = Shot::new(vec3(-10.0, -20.0, 40.0), vec3(110.0, 110.0, 0.0), 35.0);
    let all = [named("torus", true), named("monkey", true), named("cube", false), mesh(Primitive::UvSphere { segments: 64, rings: 32, radius: 1.0 }, true)];
    s.add(&named("plane", false), "4", at(vec3(125.0, 125.0, -1.0), 400.0, 0.0));
    for k in 0..10_000 {
        let mut r = Rng::new(k);
        let t = at(vec3((k % 100) as f32 * 2.5, (k / 100) as f32 * 2.5, r.f32() * 1.5), r.range(0.5, 1.2), r.f32() * 6.0);
        s.add(&all[r.index(4)], &r.index(8).to_string(), t);
    }
    s.light(LightKind::Sun, 3.0, 0.02, vec3(3.0, -2.0, 5.0), Vec3::ZERO);
    for k in 0..8 {
        let mut r = Rng::new(k + 77);
        s.scene.materials.insert(k.to_string(), Arc::new(material([r.f32(), r.f32(), r.f32()], &[("Metallic", serde_json::json!((k % 3) / 2)), ("Roughness", serde_json::json!(0.1 + 0.1 * k as f32))])));
    }
    s.scene
}

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut option = |name: &str| {
        let i = args.iter().position(|a| a == name)?;
        args.remove(i);
        Some(args.remove(i))
    };
    let named = |s: String| serde_json::Value::String(s);
    let device: Device = option("--device").map_or(Ok(Device::Auto), |d| serde_json::from_value(named(d)))?;
    let engine: Engine = option("--engine").map_or(Ok(Engine::Path), |d| serde_json::from_value(named(d)))?;
    let number = |o: Option<String>, or: u32| o.map_or(or, |s| s.parse().expect("a number"));
    let samples = number(option("--samples"), 16);
    let (frames, truth) = (number(option("--frames"), 12), number(option("--truth"), 1024));
    let size = option("--size");
    let only = option("--only");
    let log = option("--log");
    let what = args.first().cloned().unwrap_or_default();
    let (w, h) = size.as_deref().unwrap_or(if what == "film" { "960x540" } else { "1920x1080" }).split_once('x').ok_or("--size 1920x1080")?;
    let (w, h): (u32, u32) = (w.parse()?, h.parse()?);
    let settings = |samples: u32, denoise: bool| RenderSettings { engine, samples, use_denoising: denoise, use_adaptive_sampling: false, resolution_x: w, resolution_y: h, ..Default::default() };

    if log.is_some() {
        struct Print;
        impl log::Log for Print {
            fn enabled(&self, _: &log::Metadata) -> bool { true }
            fn log(&self, r: &log::Record) { println!("    {}", r.args()) }
            fn flush(&self) {}
        }
        _ = log::set_logger(&Print);
        log::set_max_level(log::LevelFilter::Debug);
    }
    let start = Instant::now();
    let mut r = Renderer::new(device)?;
    println!("{}, ready in {:.0} ms", r.device_name(), start.elapsed().as_secs_f32() * 1e3);
    match what.as_str() {
        "speed" => {
            let meshes = room_meshes();
            for (name, scene) in [("room", room(0.0, &meshes)), ("1M triangles", big_mesh()), ("10k instances", many())] {
                if only.as_ref().is_some_and(|o| !name.contains(o.as_str())) {
                    continue;
                }
                r.sync(&scene)?;
                let view = View { width: w, height: h, ..View::of(&scene)? };
                let (mut best, mut denoise) = (f32::INFINITY, f32::INFINITY);
                let mut f = r.render(&view, &settings(samples, true), &mut |_| true)?;
                let first = f.stats.clone();
                for _ in 0..if first.trace_ms > 5000.0 { 1 } else { 6 } {
                    f = r.render(&view, &settings(samples, true), &mut |_| true)?;
                    (best, denoise) = (best.min(f.stats.trace_ms), denoise.min(f.stats.denoise_ms));
                }
                println!("{name:14} sync {:6.1} ms | {samples} samples: {best:7.1} ms, {:5.0} M rays/s, {:.1} rays per sample | denoise {denoise:5.1} ms (first {:.0})", first.sync_ms, f.stats.rays as f32 / best / 1e3, f.stats.rays as f32 / (w * h * samples) as f32, first.denoise_ms);
                let mut sc = (*scene.scene).clone();
                sc.view.exposure = 0.0;
                post::finish(f, &sc, 0.0).save(std::env::temp_dir().join(format!("genga_shot_{}.png", name.replace(' ', "_"))))?;
            }
        }
        "film" => film(&mut r, args.get(1).ok_or("film OUT_DIR")?, View { width: w, height: h, ..View::of(&room(0.0, &room_meshes()))? }, frames, &settings(samples, true), &settings(truth, false))?,
        _ => return Err("shots speed | shots film OUT_DIR".into()),
    }
    r.warnings().iter().for_each(|w| println!("warning: {w}"));
    Ok(())
}

type Picture = Vec<[f32; 4]>;
/// As the eye sees it: errors in the dark count as much as in the light.
fn tone(c: &[f32; 4]) -> [f32; 3] {
    std::array::from_fn(|k| (c[k].max(0.0) / (1.0 + c[k].max(0.0))).powf(1.0 / 2.2))
}
fn film(r: &mut Renderer, out: &str, view: View, frames: u32, noisy: &RenderSettings, clean: &RenderSettings) -> std::result::Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out)?;
    let meshes = room_meshes();
    let mut results: Vec<[Picture; 4]> = vec![];
    for k in 0..frames {
        let scene = room(k as f32, &meshes);
        let view = View { camera: scene.camera.clone().unwrap(), ..view.clone() };
        r.sync(&scene)?;
        let path = format!("{out}/truth_{}_{}_{k}.f32", view.width, clean.samples);
        let truth: Picture = match std::fs::read(&path) {
            Ok(b) => b.chunks_exact(16).map(|c| *bytemuck::from_bytes(c)).collect(),
            Err(_) => {
                let c = r.render(&view, clean, &mut |_| true)?.color;
                std::fs::write(path, bytemuck::cast_slice(&c))?;
                c
            }
        };
        let raw = r.render(&view, &RenderSettings { use_denoising: false, ..noisy.clone() }, &mut |_| true)?.color;
        results.push([truth, raw, vec![], vec![]]);
    }
    for (slot, temporal) in [(2, false), (3, true)] {
        for k in 0..frames {
            let scene = room(k as f32, &meshes);
            let view = View { camera: scene.camera.clone().unwrap(), ..view.clone() };
            r.sync(&scene)?;
            if !temporal {
                // another size in between makes the denoiser forget
                r.render(&View { width: 64, height: 64, ..view.clone() }, &RenderSettings { samples: 1, ..noisy.clone() }, &mut |_| true)?;
            }
            let f = r.render(&view, noisy, &mut |_| true)?;
            if k == frames - 1 {
                println!("denoise {:.1} ms", f.stats.denoise_ms);
            }
            results[k as usize][slot] = f.color;
        }
    }
    let rms = |it: &mut dyn Iterator<Item = f32>| {
        let (mut s, mut n) = (0f64, 0u64);
        it.for_each(|d| (s, n) = (s + (d * d) as f64, n + 1));
        ((s / n as f64).sqrt() * 255.0) as f32
    };
    println!("in steps of 8 bit      error  flicker");
    for (slot, name) in [(1, "noisy"), (2, "each frame alone"), (3, "with the last frame")] {
        let error: f32 = results.iter().map(|f| rms(&mut f[slot].iter().zip(&f[0]).flat_map(|(a, b)| { let (a, b) = (tone(a), tone(b)); [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }))).sum::<f32>() / frames as f32;
        let flicker: f32 = results.windows(2).map(|w| {
            rms(&mut (0..w[0][0].len()).flat_map(|i| {
                let (a, b, ta, tb) = (tone(&w[0][slot][i]), tone(&w[1][slot][i]), tone(&w[0][0][i]), tone(&w[1][0][i]));
                std::array::from_fn::<f32, 3, _>(|k| (b[k] - a[k]) - (tb[k] - ta[k]))
            }))
        }).sum::<f32>() / (frames - 1).max(1) as f32;
        println!("{name:20} {error:7.2} {flicker:8.2}");
    }
    for (k, f) in results.iter().enumerate() {
        for (slot, name) in ["truth", "noisy", "alone", "film"].iter().enumerate() {
            let img = image::RgbImage::from_fn(view.width, view.height, |x, y| image::Rgb(tone(&f[slot][(y * view.width + x) as usize]).map(|v| (v * 255.0 * 1.1).min(255.0) as u8)));
            img.save(format!("{out}/{name}_{k:03}.png"))?;
        }
    }
    Ok(())
}
