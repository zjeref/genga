//! How long pictures take: `cargo run --release -p genga-render --example bench -- [--device OPTIX,CPU] [--engines PATH,FAST,SOLID,TOON] [--save DIR] [--only still] [--size 1920x1080]`
//!
//! `--file scenes.json` takes other scenes, `--seconds 3` is how long to try for the best time.
//!
//! Milliseconds per 1080p picture for the start-up scene, a still life and 10,000 instances of 200
//! meshes, then the cost of moving one of these instances.

mod common;
use common::*;
use genga_core::*;
use genga_render::{Renderer, View, post};
use std::{sync::Arc, time::Instant};

fn many(count: usize) -> EvalScene {
    let (mut s, ..) = load(&serde_json::from_str(include_str!("../../../tools/compare/scenes/still.json")).map(|v: Json| v["still"].clone()).unwrap(), None).unwrap();
    s.instances.truncate(1);
    s.instances[0].transform = Affine3A::from_scale(vec3(80.0, 80.0, 1.0));
    let mut r = Rng::new(3);
    let looks: Vec<String> = (0..40)
        .map(|i| {
            let mut n = Node::new("ShaderNodeBsdfPrincipled").unwrap();
            n.set_input("Base Color", &serde_json::json!([r.f32(), r.f32(), r.f32(), 1.0])).unwrap();
            n.set_input("Metallic", &serde_json::json!(if i % 4 == 0 { 1.0 } else { 0.0 })).unwrap();
            n.set_input("Roughness", &serde_json::json!(r.range(0.1, 0.9))).unwrap();
            let mut t = NodeTree::default();
            let (o, n) = (t.add(Node::new("ShaderNodeOutputMaterial").unwrap()), t.add(n));
            t.link(&n, "BSDF", &o, "Surface").unwrap();
            let name = format!("look {i}");
            s.materials.insert(name.clone(), Arc::new(Material { node_tree: t, ..Default::default() }));
            name
        })
        .collect();
    let meshes: Vec<Arc<RenderMesh>> = (0..200)
        .map(|i| {
            let mut m = match i % 4 {
                0 => Primitive::Torus { major_segments: 32 + i, minor_segments: 24, major_radius: 0.35, minor_radius: 0.15 },
                1 => Primitive::IcoSphere { subdivisions: 4, radius: 0.3 + 0.001 * i as f32 },
                2 => Primitive::Cylinder { vertices: 16 + i, radius: 0.3, depth: 0.6, caps: true },
                _ => Primitive::Cube { size: 0.5 + 0.001 * i as f32 },
            }
            .build();
            m.set_smooth(i % 4 < 2);
            Arc::new(RenderMesh::from_mesh(&m))
        })
        .collect();
    let side = (count as f32).sqrt().ceil() as usize;
    for k in 0..count {
        let at = vec3((k % side) as f32 - side as f32 * 0.5, (k / side) as f32 - 4.0, r.range(0.3, 0.9));
        let t = Affine3A::from_scale_rotation_translation(Vec3::splat(r.range(0.6, 1.4)), Quat::from_scaled_axis(r.unit_vec3() * r.range(0.0, 3.0)), at);
        let look = looks[r.next_u32() as usize % looks.len()].clone();
        s.instances.push(EvalInstance { object: format!("I{k}").into(), mesh: meshes[r.next_u32() as usize % 200].clone(), transform: t, prev_transform: t, materials: vec![Some(look)].into(), ..s.instances[0].clone() });
    }
    s
}

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    show_log();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let list = |name: &str, or: &str| option(name).unwrap_or(or.into()).split(',').map(|s| s.to_string()).collect::<Vec<_>>();
    let size = list("--size", "1920x1080")[0].split('x').map(|v| v.parse().unwrap()).collect::<Vec<u32>>();
    let read = |f: &str, name: &str| -> std::result::Result<EvalScene, Box<dyn std::error::Error>> {
        let j: Json = serde_json::from_str(&std::fs::read_to_string(format!("{}/../../tools/compare/scenes/{f}.json", env!("CARGO_MANIFEST_DIR")))?)?;
        Ok(load(&j[name], None)?.0)
    };
    let scenes: Vec<(String, EvalScene)> = match option("--file") {
        Some(f) => serde_json::from_str::<Json>(&std::fs::read_to_string(f)?)?.as_object().ok_or("a scene file is an object of scenes")?.iter().map(|(n, j)| Ok((n.clone(), load(j, None)?.0))).collect::<Result<_>>()?,
        None => vec![("startup".into(), read("startup", "startup")?), ("still".into(), read("still", "still")?), ("instances".into(), many(10_000))],
    };
    for device in list("--device", "OPTIX,CUDA,CPU") {
        let device: Device = serde_json::from_value(Json::String(device))?;
        let mut r = match Renderer::new(device) {
            Ok(r) => r,
            Err(e) => {
                println!("{device:?}: {e}");
                continue;
            }
        };
        println!("{}", r.device_name());
        for (name, scene) in &scenes {
            if option("--only").is_some_and(|o| !o.split(',').any(|o| o == name)) {
                continue;
            }
            let start = Instant::now();
            r.sync(scene)?;
            let first = start.elapsed().as_secs_f32() * 1e3;
            // one object moves
            let mut moved = scene.clone();
            moved.instances.last_mut().unwrap().transform.translation.z += 0.1;
            let start = Instant::now();
            r.sync(&moved)?;
            println!("  {name}: {} instances, sync {first:.1} ms, again after a move {:.2} ms", scene.instances.len(), start.elapsed().as_secs_f32() * 1e3);
            let view = View { width: size[0], height: size[1], ..View::of(scene)? };
            for engine in list("--engines", "PATH,FAST,TOON,SOLID") {
                let engine: Engine = serde_json::from_value(Json::String(engine))?;
                let set = RenderSettings { engine, samples: option("--samples").map_or(if device == Device::Cpu { 4 } else { 64 }, |s| s.parse().unwrap()), preview_samples: 64, use_adaptive_sampling: false, ..scene.scene.render.clone() };
                // the way the viewport does it: one picture after another, what matters is the best of a few
                let mut best = f32::MAX;
                let mut f = None;
                // others may be using the card: try for a while
                let patience: f32 = option("--seconds").map_or(3.0, |s| s.parse().unwrap());
                let since = Instant::now();
                while f.is_none() || since.elapsed().as_secs_f32() < patience {
                    let t = Instant::now();
                    let x = r.render(&view, &set, &mut |_| true)?;
                    let all = t.elapsed().as_secs_f32() * 1e3;
                    if x.stats.trace_ms < best {
                        best = x.stats.trace_ms;
                        f = Some((x, all));
                    }
                }
                let (f, all) = f.unwrap();
                let s = &f.stats;
                println!("    {engine:?}: {:.0} samples in {:.1} ms, {:.2} ms each, {:.0} million rays/s, {:.1} rays per sample; everything {all:.1} ms", s.samples, s.trace_ms, s.trace_ms / s.samples, s.rays as f32 / s.trace_ms / 1e3, s.rays as f32 / (size[0] * size[1]) as f32 / s.samples);
                if let Some(dir) = option("--save") {
                    let mut sc = (*scene.scene).clone();
                    sc.render.engine = engine;
                    post::finish(f, &sc, 1.0).save(format!("{dir}/{name}_{engine:?}_{device:?}.png"))?;
                }
            }
        }
    }
    Ok(())
}
