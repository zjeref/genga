//! Run the cases recorded by `tools/compare/nodes.py` or `surface.py` through Genga and print how far off
//! they are.
//!
//!     cargo run -p genga-render --example compare_nodes -- <folder> [limit] [only this text] [-v]

use genga_core::{glam::Vec3, *};
use genga_kernel::{math::*, shade::ShadeInput};
use genga_render::shaders::evaluate;
use serde_json::Value;
use std::path::Path;

/// Which built-in input carries a recorded channel.
fn carrier(channel: &str) -> (&'static str, &'static str) {
    match channel {
        "a" => ("ShaderNodeTexCoord", "Object"),
        "b" => ("ShaderNodeTexCoord", "Generated"),
        "c" => ("ShaderNodeVertexColor", "Color"),
        "u" => ("ShaderNodeObjectInfo", "Random"),
        "v" => ("ShaderNodeObjectInfo", "Object Index"),
        "s" => ("ShaderNodeObjectInfo", "Material Index"),
        "t" => ("ShaderNodeLightPath", "Ray Length"),
        "w" => ("ShaderNodeLightPath", "Ray Depth"),
        "l" => ("ShaderNodeNewGeometry", "Position"),
        "g" => ("ShaderNodeNewGeometry", "True Normal"),
        _ => ("GengaTime", "Seconds"),
    }
}

fn floats(v: &Value) -> Vec<f32> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect()
}
fn read_floats(p: &Path) -> Vec<f32> {
    std::fs::read(p).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
}
fn socket(v: &Value) -> SocketValue {
    match v.as_array() {
        Some(a) if a.len() == 4 => SocketValue::Color(std::array::from_fn(|i| a[i].as_f64().unwrap() as f32)),
        Some(_) => SocketValue::Vector(Vec3::from_slice(&floats(v)).to_array()),
        None => SocketValue::Float(v.as_f64().unwrap() as f32),
    }
}
/// A node with the recorded settings; its picture goes into the scene.
fn node(kind: &str, props: &Value, scene: &mut EvalScene) -> Node {
    let mut node = Node::new(kind).unwrap();
    for (p, v) in props.as_object().unwrap() {
        let mut v = v.clone();
        if p == "image" {
            let name = v.to_string();
            let colorspace = serde_json::from_value(v["colorspace"].clone()).unwrap();
            let filepath = v["file"].as_str().unwrap().to_string();
            scene.images.entry(name.clone()).or_insert_with(|| Image { filepath, colorspace, ..Default::default() }.into());
            v = name.into();
        }
        node.props.insert(p.clone(), v);
    }
    node
}

/// `surface.json`: real objects, and small trees.
fn surfaces(dir: &Path, limit: f64, only: Option<&String>, verbose: bool) -> (usize, usize) {
    let doc: Value = serde_json::from_slice(&std::fs::read(dir.join("surface.json")).unwrap()).unwrap();
    let want = read_floats(&dir.join("surface.f32"));
    let mut scene = EvalScene { base_dir: dir.into(), ..Default::default() };
    let (mut at, mut bad, mut run) = (0, 0, 0);
    for shape in doc["shapes"].as_array().unwrap() {
        let n = shape["count"].as_u64().unwrap() as usize;
        let f = |k: &str| floats(&shape["fields"][k]);
        let f3 = |k: &str| -> Vec<V3> { f(k).chunks_exact(3).map(|c| v3(c[0], c[1], c[2])).collect() };
        let f2 = |k: &str| -> Vec<V2> { f(k).chunks_exact(2).map(|c| v2(c[0], c[1])).collect() };
        let m = |k: &str| {
            let m = floats(&shape[k]);
            M34 { r: std::array::from_fn(|i| v4(m[i * 4], m[i * 4 + 1], m[i * 4 + 2], m[i * 4 + 3])) }
        };
        let one = |k: &str| {
            let v = floats(&shape[k]);
            v3(v[0], v[1], v[2])
        };
        let mut points = vec![
            ShadeInput {
                object_to_world: m("object_to_world"),
                world_to_object: m("world_to_object"),
                camera_right: one("camera_right"),
                camera_up: one("camera_up"),
                generated_scale: one("generated_scale"),
                object_color: v4(0.2, 0.5, 0.9, 0.6),
                object_index: 3.0,
                material_index: 7.0,
                ray: genga_kernel::shade::RAY_CAMERA,
                ..ShadeInput::NEUTRAL
            };
            n
        ];
        macro_rules! fill {
            ($from:ident: $($field:ident)*) => { $(for (p, x) in points.iter_mut().zip($from(stringify!($field))) { p.$field = x; })* };
        }
        fill!(f3: position normal geo_normal incoming tangent object_position object_normal generated grad_u grad_v camera_position);
        fill!(f2: uv barycentric window);
        fill!(f: tangent_sign footprint edge_distance backfacing ray_length);
        println!("{}: {n} points", shape["name"].as_str().unwrap());
        for case in doc["cases"].as_array().unwrap() {
            let want = &want[at..at + n * 3];
            at += n * 3;
            let title = format!("{} {} {}", case["nodes"]["N"]["type"].as_str().unwrap(), case["out"], case["nodes"]);
            if only.is_some_and(|o| !title.contains(o.as_str())) {
                continue;
            }
            run += 1;
            let mut tree = NodeTree::default();
            for (name, d) in case["nodes"].as_object().unwrap() {
                let mut made = node(d["type"].as_str().unwrap(), &d["props"], &mut scene);
                for (k, v) in d["inputs"].as_object().unwrap() {
                    match v.as_str() {
                        Some(l) => {
                            let (a, s) = l[1..].split_once('.').unwrap();
                            tree.links.push(Link { from_node: a.into(), from_socket: s.into(), to_node: name.clone(), to_socket: k.clone() });
                        }
                        None => {
                            made.inputs.insert(k.clone(), socket(v));
                        }
                    }
                }
                tree.nodes.insert(name.clone(), made);
            }
            let got = match evaluate(&scene, &tree, "N", case["out"].as_str().unwrap(), &points) {
                Ok(g) => g,
                Err(e) => {
                    println!("  ERROR {title}: {e}");
                    bad += 1;
                    continue;
                }
            };
            let off: Vec<f64> = got.iter().zip(want.chunks_exact(3)).map(|(g, w)| (0..3).map(|i| (g[i] - w[i]).abs() as f64).fold(0.0, f64::max)).collect();
            let mean = off.iter().sum::<f64>() / n as f64;
            let top = (0..n).max_by(|a, b| off[*a].total_cmp(&off[*b])).unwrap();
            if mean > limit || mean.is_nan() {
                bad += 1;
                println!("  mean {mean:.5} max {:.4}  {title}", off[top]);
                if verbose {
                    for i in [top, 0, n / 3, n / 2, n - 1] {
                        println!("      point {i}: got {:.4?} want {:.4?}", got[i], &want[i * 3..i * 3 + 3]);
                    }
                }
            }
        }
    }
    (bad, run)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let limit: f64 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(1e-3);
    let verbose = args.iter().any(|a| a == "-v");
    let (bad, run) = compare(Path::new(&args[0]), limit, args.get(2).filter(|a| *a != "-v"), verbose);
    println!("{bad} of {run} cases differ by more than {limit}");
}
/// Prints the cases of a folder that are off by more than `limit`; returns how many, and how many ran.
pub fn compare(dir: &Path, limit: f64, only: Option<&String>, verbose: bool) -> (usize, usize) {
    if dir.join("surface.json").exists() {
        return surfaces(dir, limit, only, verbose);
    }
    let doc: Value = serde_json::from_slice(&std::fs::read(dir.join("cases.json")).unwrap()).unwrap();
    let want = read_floats(&dir.join("values.f32"));
    let ch = |k: &str| floats(&doc["points"][k]);
    let [a, b, c, l, g] = ["a", "b", "c", "l", "g"].map(ch);
    let [u, v, s, t, w, e] = ["u", "v", "s", "t", "w", "e"].map(ch);
    let at = |p: &[f32], i: usize| v3(p[i * 3], p[i * 3 + 1], p[i * 3 + 2]);
    let points: Vec<ShadeInput> = (0..u.len())
        .map(|i| ShadeInput {
            object_position: at(&a, i),
            generated: at(&b, i),
            color: at(&c, i).extend(1.0),
            object_random: u[i],
            object_index: v[i],
            material_index: s[i],
            ray_length: t[i],
            ray_depth: w[i],
            position: at(&l, i),
            geo_normal: at(&g, i),
            time: e[i],
            ..ShadeInput::NEUTRAL
        })
        .collect();
    let mut scene = EvalScene { base_dir: dir.into(), ..Default::default() };
    let (mut bad, mut run) = (0, 0);
    let mut worst: IndexMap<String, (f64, usize)> = IndexMap::new();
    for (k, case) in doc["cases"].as_array().unwrap().iter().enumerate() {
        let kind = case["type"].as_str().unwrap();
        let title = format!("{kind} {} {} {}", case["output"].as_str().unwrap(), case["props"], case["inputs"]);
        if only.is_some_and(|o| !title.contains(o.as_str())) {
            continue;
        }
        run += 1;
        let mut tree = NodeTree::default();
        let node = node(kind, &case["props"], &mut scene);
        tree.nodes.insert("N".into(), node);
        for (name, v) in case["inputs"].as_object().unwrap() {
            match v.as_str() {
                Some(ch) => {
                    let (kind, out) = carrier(&ch[1..]);
                    tree.nodes.entry(ch.into()).or_insert_with(|| Node::new(kind).unwrap());
                    tree.links.push(Link { from_node: ch.into(), from_socket: out.into(), to_node: "N".into(), to_socket: name.clone() });
                }
                None => {
                    tree.nodes["N"].inputs.insert(name.clone(), socket(v));
                }
            }
        }
        // Blender merges equal nodes, so the case that reads Alpha speaks for its neighbour too
        let twin = |j: usize| doc["cases"].get(j).is_some_and(|c| c["output"] == "Alpha" && c["props"] == case["props"] && c["inputs"] == case["inputs"]);
        if twin(k + 1) {
            tree.nodes.insert("reader".into(), Node::new("NodeReroute").unwrap());
            tree.links.push(Link { from_node: "N".into(), from_socket: "Alpha".into(), to_node: "reader".into(), to_socket: "Input".into() });
        }
        let got = match evaluate(&scene, &tree, "N", case["output"].as_str().unwrap(), &points) {
            Ok(g) => g,
            Err(e) => {
                println!("ERROR {title}: {e}");
                bad += 1;
                continue;
            }
        };
        let want = &want[k * points.len() * 3..][..points.len() * 3];
        let (mut sum, mut top, mut size) = (0.0, (0.0, 0), 0.0);
        for (i, g) in got.iter().flatten().enumerate() {
            let e = ((g - want[i]) as f64).abs();
            let e = if e.is_nan() { 1e9 } else { e };
            sum += e;
            size += want[i].abs() as f64;
            if e > top.0 {
                top = (e, i);
            }
        }
        let n = want.len() as f64;
        // big numbers: relative error counts
        let mean = sum / n / (size / n).max(1.0);
        let w = worst.entry(kind.into()).or_insert((0.0, 0));
        *w = (w.0.max(mean), w.1 + 1);
        if mean > limit {
            bad += 1;
            println!("#{k} mean {mean:.5} max {:.4}  {title}", top.0);
            if verbose {
                let i = top.1 / 3;
                for i in [i, 0, 1, 2] {
                    println!("    point {i}: got {:?} want {:?}  a {:?} b {:?} c {:?} l {:?} u {} v {} s {} e {}", got[i], &want[i * 3..i * 3 + 3], &a[i * 3..i * 3 + 3], &b[i * 3..i * 3 + 3], &c[i * 3..i * 3 + 3], &l[i * 3..i * 3 + 3], u[i], v[i], s[i], e[i]);
                }
            }
        }
    }
    for (k, (m, n)) in worst {
        println!("  {k:<32} {n:>4} cases, worst mean {m:.6}");
    }
    (bad, run)
}
