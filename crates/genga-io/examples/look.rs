//! Load a file, say what is in it, and draw it with its textures:
//! `look file.glb [out.png] [frame=12] [dir=-0.6,1,-0.4] [size=900] [views=4] [close=head] [happy=1] [leftUpperArm=0,0,60] [play=1]`
//!
//! `name=1` sets an expression, `bone=x,y,z` turns a (human) bone by degrees in its own axes.

use genga_core::*;
use genga_eval::{Evaluator, Quality};
use genga_io::{bake::*, *};
use std::collections::HashMap;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let t = std::time::Instant::now();
    let r = match import(&args[0], &ImportOptions { toon: !args.iter().any(|a| a == "toon=0"), ..Default::default() }) {
        Ok(r) => r,
        Err(e) => return println!("ERROR {e}"),
    };
    println!("{} loaded in {:.3} s", args[0], t.elapsed().as_secs_f32());
    println!("info {}", Value::Object(r.info.clone()));
    r.warnings.iter().for_each(|w| println!("warning: {w}"));
    let mut doc = r.doc;
    for (n, o) in &doc.objects {
        println!("{n:?} {} parent {:?} at {:.3} rot {:.3} scale {:.3}", o.data.type_name(), o.parent, o.location, o.rotation(), o.scale);
    }
    for (n, m) in &doc.meshes {
        m.validate().unwrap();
        let b = m.bounds();
        println!("mesh {n:?}: {} v {} e {} f, slots {:?}, uv {:?}, keys {}, custom normals {}, sharp {}, smooth {}, box {:.3} {:.3}", m.vert_count(), m.edge_count(), m.face_count(), m.materials, m.uv_maps.iter().map(|u| &u.name).collect::<Vec<_>>(), m.shape_keys.len(), !m.corner_normals.is_empty(), m.edge_sharp.iter().filter(|s| **s != 0).count(), m.face_smooth.iter().filter(|s| **s != 0).count(), b.min, b.max);
    }
    let Some(out) = args.get(1).filter(|a| !a.contains('=')) else { return };

    let get = |k: &str| args.iter().find_map(|a| a.strip_prefix(k)?.strip_prefix('='));
    let numbers = |s: &str| s.split(',').filter_map(|x| x.parse::<f32>().ok()).collect::<Vec<f32>>();
    let arm = doc.objects.iter().find(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|o| o.0.clone());
    if let Some(arm) = &arm {
        let ObjectData::Armature(a) = doc.objects[arm].data.clone() else { unreachable!() };
        let a = doc.armatures[&a].clone();
        for x in args[2..].iter().filter_map(|a| a.split_once('=')) {
            let o = doc.object_mut(arm).unwrap();
            if a.expressions.contains_key(x.0) {
                o.expressions.insert(x.0.into(), x.1.parse().unwrap());
            } else if let Some(b) = a.humanoid.get(x.0).or(a.bones.get_key_value(x.0).map(|k| k.0)) {
                let v = numbers(x.1);
                let p = o.pose.bones.entry(b.clone()).or_default();
                p.rotation_quaternion *= Quat::from_euler(glam::EulerRot::XYZ, v[0].to_radians(), v[1].to_radians(), v[2].to_radians());
            }
        }
        if get("play").is_none() && get("frame").is_none() {
            doc.object_mut(arm).unwrap().animation = Default::default();
        }
    }
    let frame = get("frame").map_or(1.0, |f| f.parse().unwrap());
    let mut ev = Evaluator::new();
    let scene = ev.eval(&doc, frame, Quality::Render);
    ev.warnings().iter().for_each(|w| println!("eval: {w}"));
    println!("frame {frame}, world box {:.3?}", (scene.bounds().min, scene.bounds().max));
    let size: usize = get("size").map_or(900, |s| s.parse().unwrap());
    let dirs = match (get("dir"), get("views").map_or(1, |v| v.parse().unwrap())) {
        (Some(d), _) => vec![Vec3::from_slice(&numbers(d))],
        (_, 1) => vec![vec3(-0.5, 1.0, -0.3)],
        (_, 2) => vec![vec3(-0.5, 1.0, -0.3), vec3(0.5, -1.0, -0.3)],
        _ => vec![vec3(-0.5, 1.0, -0.3), Vec3::Y, Vec3::NEG_X, vec3(0.5, -1.0, -0.3)],
    };
    // what to look at
    let mut around = scene.bounds();
    if let (Some(b), Some(arm)) = (get("close"), &arm) {
        let ObjectData::Armature(a) = &doc.objects[arm].data else { unreachable!() };
        let a = &doc.armatures[a];
        let i = a.bones.get_index_of(a.humanoid.get(b).map_or(b, |s| s)).unwrap();
        let m = scene.objects[arm].matrix_world * scene.objects[arm].bones[i];
        let r = get("radius").map_or(0.2, |r| r.parse().unwrap());
        let c = Vec3::from(m.translation) + Vec3::Z * 0.06;
        around = Aabb::new(c - Vec3::splat(r), c + Vec3::splat(r));
    }
    let across = if dirs.len() > 1 { 2 } else { 1 };
    let down = dirs.len().div_ceil(2);
    let mut p = image::RgbImage::new((size * across) as u32, (size * down) as u32);
    let looks = looks(&doc, &scene);
    for (k, d) in dirs.iter().enumerate() {
        let part = draw(&scene, &looks, &around, d.normalize(), size);
        image::imageops::replace(&mut p, &part, (k % 2 * size) as i64, (k / 2 * size) as i64);
    }
    p.save(out).unwrap();
}

struct Look<'a> {
    toon: bool,
    /// colour, shade, emission, alpha, roughness, metallic, rim
    inputs: [Source<'a>; 7],
    strength: f32,
    culling: bool,
}
fn looks<'a>(doc: &'a Doc, scene: &'a EvalScene) -> HashMap<&'a str, Look<'a>> {
    scene.materials.iter().filter_map(|(n, m)| {
        let (s, node) = m.node_tree.surface()?;
        let b = Baker::new(doc, &m.node_tree);
        let toon = node.kind == "GengaToon";
        let names = if toon { ["Color", "Shade Color", "Emission Color", "Alpha", "Shade Shift", "Shade Softness", "Rim Color"] } else { ["Base Color", "Base Color", "Emission Color", "Alpha", "Roughness", "Metallic", "Specular Tint"] };
        let inputs = names.map(|i| b.input(s, i).unwrap_or_else(|e| {
            println!("material {n:?} {i}: {e}");
            Source::Is(Vec4::ONE)
        }));
        let strength = node.inputs.get("Emission Strength").map_or(1.0, |v| v.as_f32());
        Some((&**n, Look { toon, inputs, strength, culling: m.use_backface_culling }))
    }).collect()
}

fn draw(scene: &EvalScene, looks: &HashMap<&str, Look>, around: &Aabb, dir: Vec3, size: usize) -> image::RgbImage {
    let r = around.radius().max(1e-4) * 1.02;
    let q = look_rotation(dir);
    let (right, up) = (q * Vec3::X, q * Vec3::Y);
    let c = around.center();
    let px = |p: Vec3| vec3(((p - c).dot(right) / r * 0.5 + 0.5) * size as f32, (0.5 - (p - c).dot(up) / r * 0.5) * size as f32, (p - c).dot(dir));
    let light = (-dir * 0.4 + up * 0.5 - right * 0.35).normalize();
    let mut depth = vec![f32::INFINITY; size * size];
    let mut rgb = vec![Vec3::splat(0.03); size * size];
    for pass in 0..2 {
        for it in &scene.instances {
            let m = &it.mesh;
            let pos: Vec<Vec3> = m.positions.iter().map(|p| px(it.transform.transform_point3(*p))).collect();
            let nm = it.transform.matrix3.inverse().transpose();
            let mirrored = it.transform.matrix3.determinant() < 0.0;
            for (k, t) in m.indices.iter().enumerate() {
                let [a, b, c] = t.map(|i| pos[i as usize]);
                let area = (b - a).truncate().perp_dot((c - a).truncate());
                let look = it.materials.get(m.tri_material[k] as usize).and_then(|n| looks.get(&**n.as_ref()?));
                let front = (area < 0.0) != mirrored;
                if area == 0.0 || !area.is_finite() || (!front && look.is_some_and(|l| l.culling)) {
                    continue;
                }
                let lo = a.min(b).min(c).floor().max(Vec3::ZERO);
                let hi = a.max(b).max(c).ceil().min(Vec3::splat(size as f32));
                for y in lo.y as usize..hi.y as usize {
                    for x in lo.x as usize..hi.x as usize {
                        let p = vec2(x as f32 + 0.5, y as f32 + 0.5);
                        let u = (b.truncate() - p).perp_dot(c.truncate() - p) / area;
                        let v = (c.truncate() - p).perp_dot(a.truncate() - p) / area;
                        let w = 1.0 - u - v;
                        let z = a.z * u + b.z * v + c.z * w;
                        let i = y * size + x;
                        if u < 0.0 || v < 0.0 || w < 0.0 || z >= depth[i] {
                            continue;
                        }
                        let [i0, i1, i2] = t.map(|i| i as usize);
                        let uv = if m.uvs.is_empty() { Vec2::ZERO } else { m.uvs[i0] * u + m.uvs[i1] * v + m.uvs[i2] * w };
                        let color = if m.colors.is_empty() { Vec4::ONE } else { Vec4::from(m.colors[i0]) * u + Vec4::from(m.colors[i1]) * v + Vec4::from(m.colors[i2]) * w };
                        let n = Vec3::from(nm * Vec3A::from(m.normals[i0] * u + m.normals[i1] * v + m.normals[i2] * w)).normalize_or(Vec3::Z);
                        let n = if front { n } else { -n };
                        let place = Place { uv: vec![uv; 8], color };
                        let Some(l) = look else {
                            if pass == 0 {
                                depth[i] = z;
                                rgb[i] = Vec3::splat(0.6) * (0.25 + 0.75 * n.dot(light).max(0.0));
                            }
                            continue;
                        };
                        let g = |k: usize| l.inputs[k].at(&place);
                        let alpha = g(3).x.clamp(0.0, 1.0);
                        if (pass == 0) != (alpha > 0.99) || alpha < 0.004 {
                            continue;
                        }
                        let nl = n.dot(light);
                        let glow = g(2).truncate() * l.strength;
                        let c = if l.toon {
                            let (shift, soft) = (g(4).x, g(5).x.max(0.01));
                            g(1).truncate().lerp(g(0).truncate(), smoothstep(-shift - soft, -shift + soft, nl)) + glow
                        } else {
                            let (base, metal, rough) = (g(0).truncate(), g(5).x, g(4).x.clamp(0.05, 1.0));
                            let half = (light - dir).normalize();
                            let shine = n.dot(half).max(0.0).powf(2.0 / (rough * rough * rough * rough).max(1e-4)) * (1.0 - rough) * 1.5;
                            base * (0.25 + 0.75 * nl.max(0.0)) * (1.0 - 0.5 * metal) + Vec3::splat(0.04).lerp(base, metal) * shine + glow
                        };
                        if pass == 0 {
                            depth[i] = z;
                        }
                        rgb[i] = rgb[i].lerp(c, alpha);
                    }
                }
            }
        }
    }
    image::RgbImage::from_fn(size as u32, size as u32, |x, y| image::Rgb(color::linear_to_srgb8(rgb[y as usize * size + x as usize].to_array())))
}
