//! How long the shader side takes: compiling, running, reading pictures, baking worlds.
//!
//!     cargo run --release -p genga-render --example shader_speed [picture...]

use genga_core::*;
use genga_kernel::{math::*, shade::*, svm};
use genga_render::shaders::ShaderSet;
use std::{hint::black_box, sync::Arc, time::Instant};

fn chain(kinds: &[&str], links: &[(usize, &str, usize, &str)], ends: &[(usize, &str, &str)]) -> NodeTree {
    let mut t = NodeTree::principled();
    let p = t.surface().unwrap().0.clone();
    let names: Vec<String> = kinds.iter().map(|k| t.add(Node::new(k).unwrap())).collect();
    for (a, from, b, to) in links {
        t.link(&names[*a], from, &names[*b], to).unwrap();
    }
    for (a, from, to) in ends {
        t.link(&names[*a], from, &p, to).unwrap();
    }
    t
}
fn material(node_tree: NodeTree) -> Arc<Material> {
    Arc::new(Material { node_tree, ..Default::default() })
}
/// Coordinates, noise, cells, ramp, bump: a usual procedural material.
fn usual() -> NodeTree {
    chain(
        &["ShaderNodeTexCoord", "ShaderNodeMapping", "ShaderNodeTexNoise", "ShaderNodeValToRGB", "ShaderNodeTexVoronoi", "ShaderNodeMath", "ShaderNodeBump"],
        &[(0, "Object", 1, "Vector"), (1, "Vector", 2, "Vector"), (1, "Vector", 4, "Vector"), (2, "Fac", 3, "Fac"), (2, "Fac", 5, "Value"), (4, "Distance", 5, "Value_001"), (5, "Value", 6, "Height")],
        &[(3, "Color", "Base Color"), (6, "Normal", "Normal")],
    )
}
fn points() -> Vec<ShadeInput> {
    (0..20000)
        .map(|i| {
            let r = |k: f32| (i as f32 * k).fract();
            let q = v3(r(0.618_034) * 4.0, r(0.754_877) * 4.0, r(0.569_84) * 4.0);
            ShadeInput { position: q, object_position: q, generated: q * 0.25, uv: v2(r(0.7548), r(0.5698)), footprint: 0.002, footprint_uv: 0.001, rnd: v2(r(0.41), r(0.73)), ..ShadeInput::NEUTRAL }
        })
        .collect()
}
/// Nanoseconds per call on one thread: the best of many short rounds, so other programs do not count.
fn time(set: &ShaderSet, all: &[ShadeInput]) -> f64 {
    let host = set.on_host();
    let p = host.programs();
    let mut best = f64::MAX;
    for all in all.chunks(200).cycle().take(1000) {
        let start = Instant::now();
        for s in all {
            black_box(unsafe { svm::surface(&p, set.materials[0].start, s, &NoProbe) });
        }
        best = best.min(start.elapsed().as_nanos() as f64 / all.len() as f64);
    }
    best
}
fn one(t: NodeTree, images: &[(String, Arc<Image>)]) -> ShaderSet {
    let mut sc = EvalScene::default();
    sc.materials.insert("M".into(), material(t));
    sc.images.extend(images.iter().cloned());
    let mut s = ShaderSet::default();
    for w in s.update(&sc) {
        println!("  {w}");
    }
    s
}

fn main() {
    let mut sc = EvalScene::default();
    for i in 0..200 {
        let mut t = usual();
        t.nodes.values_mut().find(|n| n.kind == "ShaderNodeTexNoise").unwrap().inputs.insert("Scale".into(), SocketValue::Float(i as f32));
        sc.materials.insert(format!("M{i}"), material(t));
    }
    let mut s = ShaderSet::default();
    let start = Instant::now();
    s.update(&sc);
    let first = start.elapsed();
    let start = Instant::now();
    s.update(&sc);
    println!("200 materials of 9 nodes: {first:?}, {} words; nothing changed: {:?}", s.code.len(), start.elapsed());
    let mut t = usual();
    t.nodes.values_mut().next().unwrap().location = [1.0, 2.0];
    sc.materials["M7"] = material(t);
    let start = Instant::now();
    s.update(&sc);
    println!("one changed: {:?}", start.elapsed());

    let all = points();
    let noise = |k: &str| chain(&[k], &[], &[(0, if k == "ShaderNodeTexVoronoi" { "Color" } else { "Fac" }, "Roughness")]);
    let picture = Image { generated: Some(GeneratedImage { width: 2048, height: 2048, color: [1.0; 4], uv_grid: true }), ..Default::default() };
    let images = [("I".to_string(), Arc::new(picture))];
    let mut textured = chain(&["ShaderNodeTexImage", "ShaderNodeTexImage", "ShaderNodeNormalMap", "ShaderNodeTexImage"], &[(1, "Color", 2, "Color")], &[(0, "Color", "Base Color"), (2, "Normal", "Normal"), (3, "Color", "Roughness")]);
    for (i, n) in textured.nodes.values_mut().filter(|n| n.kind == "ShaderNodeTexImage").enumerate() {
        n.props.insert("image".into(), "I".into());
        n.props.insert("extension".into(), ["REPEAT", "EXTEND", "MIRROR"][i].into());
    }
    let mut mapped = chain(&["ShaderNodeObjectInfo"], &[], &[(0, "Random", "Roughness")]);
    println!("shading, one thread:");
    println!("  Principled, one linked number {:.0} ns", time(&one(std::mem::take(&mut mapped), &[]), &all));
    println!("  Noise {:.0} ns, Voronoi {:.0} ns", time(&one(noise("ShaderNodeTexNoise"), &[]), &all), time(&one(noise("ShaderNodeTexVoronoi"), &[]), &all));
    println!("  noise + cells + ramp + bump {:.0} ns", time(&one(usual(), &[]), &all));
    println!("  three pictures and a normal map {:.0} ns", time(&one(textured, &images), &all));

    let world = |kind: &str| {
        let mut t = NodeTree::world_color([1.0; 3], 1.0);
        let sky = t.add(Node::new(kind).unwrap());
        let b = t.find("ShaderNodeBackground").unwrap().0.clone();
        t.link(&sky, "Color", &b, "Color").unwrap();
        EvalScene { world: Some(Arc::new(World { node_tree: t, ..Default::default() })), ..Default::default() }
    };
    for kind in ["ShaderNodeTexSky", "GengaSkyAnime", "ShaderNodeTexNoise"] {
        let sc = world(kind);
        let mut s = ShaderSet::default();
        let start = Instant::now();
        s.update(&sc);
        println!("world of {kind}, {}x{}: {:?}", s.world.width, s.world.height, start.elapsed());
    }

    let files: Vec<String> = std::env::args().skip(1).collect();
    if !files.is_empty() {
        let mut sc = EvalScene::default();
        for f in &files {
            sc.images.insert(f.clone(), Arc::new(Image { filepath: f.clone(), ..Default::default() }));
            let mut t = chain(&["ShaderNodeTexImage"], &[], &[(0, "Color", "Base Color")]);
            t.nodes.values_mut().find(|n| n.kind == "ShaderNodeTexImage").unwrap().props.insert("image".into(), f.as_str().into());
            sc.materials.insert(f.clone(), material(t));
        }
        let start = Instant::now();
        for w in ShaderSet::default().update(&sc) {
            println!("  {w}");
        }
        println!("{} pictures: {:?}", files.len(), start.elapsed());
    }
}
