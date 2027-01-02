//! Is the light right? Known brightness, energy, and the bookkeeping of the renderer. Everything runs
//! on the processor, whose pictures the other devices repeat (`device::tests`).

#[path = "../examples/common/mod.rs"]
mod common;
use crate::{device::*, lights, sync::Synced, tables::tables, *};
use genga_kernel::{bsdf::Bsdf, light, math as km, sampling::Sampler, shade::*};
use serde_json::{Value, json};
use std::{collections::BTreeSet, f32::consts::PI, sync::Arc};

fn trace(scene: &EvalScene) -> Frame {
    trace_with(scene, |_| {})
}
fn trace_with(scene: &EvalScene, set: impl Fn(&mut RenderSettings)) -> Frame {
    let mut s = scene.scene.render.clone();
    set(&mut s);
    let mut r = Renderer::new(Device::Cpu).unwrap();
    r.sync(scene).unwrap();
    r.render(&View::of(scene).unwrap(), &s, &mut |_| true).unwrap()
}
fn scene(j: Value) -> EvalScene {
    common::load(&j, None).unwrap().0
}
fn mean(f: &Frame) -> [f32; 4] {
    std::array::from_fn(|k| f.color.iter().map(|c| c[k]).sum::<f32>() / f.color.len() as f32)
}
fn at(f: &Frame, x: u32, y: u32) -> [f32; 4] {
    f.color[(y * f.width + x) as usize]
}
/// A sphere that fills the picture.
fn ball(material: Value) -> Value {
    json!({ "size": [12, 12], "samples": 256, "bounces": 64, "world": [1, 1, 1], "camera": { "location": [0, -6, 0], "target": [0, 0, 0], "data": { "lens": 200 } }, "objects": [{ "type": "sphere", "material": material }] })
}

/// Under light that comes evenly from everywhere, a white thing is as bright as the light: nothing
/// may be lost and nothing gained, whatever it is made of.
#[test]
fn white_furnace() {
    let p = |i: Value| json!({ "inputs": i });
    let white = json!([1, 1, 1, 1]);
    let node = |n: &str, r: f32| json!({ "node": n, "inputs": { "Color": white, "Roughness": r } });
    let cases = [
        ("diffuse", json!({ "node": "ShaderNodeBsdfDiffuse", "inputs": { "Color": white } }), 0.002),
        ("rough diffuse", node("ShaderNodeBsdfDiffuse", 1.0), 0.01),
        ("translucent", json!({ "node": "ShaderNodeBsdfTranslucent", "inputs": { "Color": white } }), 0.002),
        ("glossy", node("ShaderNodeBsdfGlossy", 0.6), 0.02),
        ("mirror", node("ShaderNodeBsdfGlossy", 0.0), 0.001),
        ("glass", node("ShaderNodeBsdfGlass", 0.0), 0.002),
        ("rough glass", node("ShaderNodeBsdfGlass", 0.5), 0.03),
        ("plastic", p(json!({ "Base Color": white, "Roughness": 0.4 })), 0.02),
        ("metal", p(json!({ "Base Color": white, "Metallic": 1.0, "Roughness": 0.9 })), 0.02),
        ("half metal", p(json!({ "Base Color": white, "Metallic": 0.5, "Roughness": 0.3 })), 0.02),
        ("half glass", p(json!({ "Base Color": white, "Transmission Weight": 0.5, "Roughness": 0.2 })), 0.02),
        ("varnish", p(json!({ "Base Color": white, "Coat Weight": 1.0, "Coat Roughness": 0.2 })), 0.03),
    ];
    for (name, material, off) in cases {
        let c = mean(&trace(&scene(ball(material))));
        assert!((0..3).all(|k| (c[k] - 1.0).abs() < off) && (c[3] - 1.0).abs() < 1e-4, "{name}: {c:?}");
    }
    // walks through white wax are given up at some point; measured in Cycles: 0.919
    let wax = p(json!({ "Base Color": white, "Subsurface Weight": 1.0, "Subsurface Scale": 0.01, "Subsurface Radius": [1, 1, 1] }));
    let c = mean(&trace(&scene(ball(wax))));
    assert!((c[0] - 0.919).abs() < 0.01, "wax: {c:?}");
}

/// White floor, seen by a pinhole that sees next to nothing else, 2 m under the lamp.
fn floor_under(lamp: Value) -> f32 {
    let s = json!({ "size": [4, 4], "samples": 512, "bounces": 0, "camera": { "location": [0.5, -0.5, 1.5], "target": [0, 0, 0], "data": { "lens": 5000 } }, "lights": [lamp],
        "objects": [{ "type": "plane", "material": { "node": "ShaderNodeBsdfDiffuse", "inputs": { "Color": [1, 1, 1, 1] } } }] });
    mean(&trace(&scene(s)))[0]
}
#[test]
fn lamps_have_the_brightness_of_blenders() {
    let lamp = |kind: &str, data: Value| json!({ "type": kind, "location": [0, 0, 2], "target": [0, 0, 0], "data": data });
    let point = 100.0 / (4.0 * PI * PI * 4.0);
    // a square of light seen from the middle below it, one quarter: X = Y = 0.5 / 2
    let (x, side) = (0.25f32, 1.0f32);
    let quarter = x / (1.0 + x * x).sqrt() * (x / (1.0 + x * x).sqrt()).atan() / PI;
    let cases = [
        (lamp("POINT", json!({ "energy": 100, "shadow_soft_size": 0 })), point),
        (lamp("POINT", json!({ "energy": 100, "shadow_soft_size": 0.05 })), point),
        (lamp("SPOT", json!({ "energy": 100, "shadow_soft_size": 0, "spot_size": 1.0 })), point),
        (lamp("SUN", json!({ "energy": 3, "angle": 0 })), 3.0 / PI),
        (lamp("SUN", json!({ "energy": 3, "angle": 0.3 })), 3.0 / PI),
        (lamp("AREA", json!({ "energy": 100, "shape": "SQUARE", "size": side })), 100.0 / (PI * side * side) * 4.0 * quarter),
        (lamp("AREA", json!({ "energy": 100, "shape": "DISK", "size": 2.0 })), 100.0 / (PI * PI) * (1.0 / 5.0)),
    ];
    for (l, right) in cases {
        let c = floor_under(l.clone());
        assert!((c / right - 1.0).abs() < 0.01, "{l}: {c}, should be {right}");
    }
}
/// A lamp and a glowing square of the same size and radiance light the floor equally, although one is
/// found by its lamp record and the other through its triangles; two sides shine, one faces the floor.
#[test]
fn glowing_things_light_like_lamps() {
    let base = |lights: Value, more: Value| {
        let mut objects = vec![json!({ "type": "plane", "scale": [4, 4, 1], "material": { "inputs": { "Base Color": [0.8, 0.8, 0.8, 1], "Roughness": 0.25 } } })];
        objects.extend(more.as_array().unwrap().iter().cloned());
        let s = json!({ "size": [24, 16], "samples": 512, "bounces": 1, "camera": { "location": [0, -5, 2], "target": [0, 0, 0], "data": { "lens": 50 } }, "lights": lights, "objects": objects });
        mean(&trace(&scene(s)))[0]
    };
    let lamp = base(json!([{ "type": "AREA", "location": [0, 1, 1.5], "target": [0, 1, 0], "data": { "energy": 4.0 * PI, "shape": "SQUARE", "size": 1.0 } }]), json!([]));
    let glow = |m: Value| base(json!([]), json!([{ "type": "plane", "location": [0, 1, 1.5], "scale": [0.5, 0.5, 1], "material": m, "set": { "visible_camera": false } }]));
    let mesh = glow(json!({ "node": "ShaderNodeEmission", "inputs": { "Color": [1, 1, 1, 1], "Strength": 4.0 } }));
    assert!((mesh / lamp - 1.0).abs() < 0.01, "lamp {lamp}, mesh {mesh}");
    // varnish keeps some of the glow for itself, however the light is found
    let coated = json!({ "inputs": { "Base Color": [0, 0, 0, 1], "Specular IOR Level": 0.0, "Emission Color": [1, 1, 1, 1], "Emission Strength": 4.0, "Coat Weight": 1.0, "Coat IOR": 1.5 } });
    let c = glow(coated);
    assert!(c / mesh > 0.85 && c / mesh < 0.96, "coated {c}, bare {mesh}");
}

/// A drawing asks only a few lights. All triangles of a glowing thing together are one of them: they must
/// not push out the lamps, and must be as bright as a lamp of the same power.
#[test]
fn glowing_things_light_drawings_too() {
    let draw = |lights: Value, glow: f32| {
        let mut objects = vec![json!({ "type": "plane", "scale": [4, 4, 1], "material": { "inputs": { "Base Color": [0.8, 0.8, 0.8, 1] } } })];
        if glow > 0.0 {
            let m = json!({ "node": "ShaderNodeEmission", "inputs": { "Color": [1, 1, 1, 1], "Strength": glow } });
            objects.push(json!({ "type": "sphere", "location": [0, 1, 1.5], "scale": [0.2, 0.2, 0.2], "material": m, "set": { "visible_camera": false } }));
        }
        let s = json!({ "size": [24, 16], "camera": { "location": [0, -5, 2], "target": [0, 0, 0], "data": { "lens": 50 } }, "lights": lights, "objects": objects });
        let s = scene(s);
        assert!(glow == 0.0 || s.instances.iter().any(|i| i.mesh.tri_count() > 256), "as many triangles as in the lamp that made a room black");
        mean(&trace_with(&s, |r| r.engine = Engine::Toon))[0]
    };
    let lamp = |energy: f32, x: f32| json!([{ "type": "POINT", "location": [x, 1, 1.5], "data": { "energy": energy, "shadow_soft_size": 0.2 } }]);
    let (one, both) = (draw(lamp(20.0, 1.0), 0.0), draw(lamp(20.0, 1.0), 1e-4));
    assert!(one > 0.1 && (both / one - 1.0).abs() < 0.02, "a lamp {one}, and one more thing that hardly glows {both}");
    // power of a ball with radiance 1: pi times its skin
    let energy = 4.0 * (PI * 0.2f32).powi(2) * 2.0;
    let (want, got) = (draw(lamp(energy, 0.0), 0.0), draw(json!([]), 2.0));
    assert!(want > 0.05 && (got / want - 1.0).abs() < 0.1, "a lamp {want}, a glowing ball of the same power {got}");
}

/// Choosing directions the way a surface does and choosing them evenly must give the same light, and
/// the stated density must be the real one. Otherwise combining both ways goes wrong.
#[test]
fn surfaces_sample_what_they_evaluate() {
    let shiny = Closure { kind: CLOSURE_PRINCIPLED, color: km::v3(0.8, 0.5, 0.2), roughness: 0.4, ..Closure::DEFAULT };
    let list = [
        ("diffuse", Closure { kind: CLOSURE_DIFFUSE, color: km::V3::ONE, diffuse_roughness: 0.7, ..Closure::DEFAULT }),
        ("translucent", Closure { kind: CLOSURE_TRANSLUCENT, color: km::V3::ONE, ..Closure::DEFAULT }),
        ("sheen", Closure { kind: CLOSURE_SHEEN, color: km::V3::ONE, sheen_roughness: 0.5, ..Closure::DEFAULT }),
        ("glass", Closure { kind: CLOSURE_GLASS, color: km::V3::ONE, roughness: 0.5, ior: 1.4, ..Closure::DEFAULT }),
        ("plastic", shiny),
        ("brushed metal", Closure { metallic: 1.0, anisotropic: 0.7, tangent: km::v3(1.0, 0.0, 0.0), ..shiny }),
        ("half glass", Closure { transmission: 0.5, ..shiny }),
        ("everything", Closure { coat: 0.8, coat_roughness: 0.3, sheen: 0.5, sheen_roughness: 0.4, metallic: 0.3, transmission: 0.4, ..shiny }),
    ];
    const N: u32 = 1 << 15;
    let up = km::v3(0.0, 0.0, 1.0);
    for (name, c) in list {
        for (wo, inside) in [(km::v3(0.5, 0.2, 0.7).normalize(), false), (km::v3(-0.9, 0.0, 0.3).normalize(), true)] {
            let b = unsafe { Bsdf::new(tables().as_ptr(), &Closure { normal: up, coat_normal: up, ..c }, up, wo, inside, 0.0) };
            let (mut even, mut density, mut drawn, mut absorbed) = ([0f64; 3], 0f64, [0f64; 3], 0u32);
            for i in 0..N {
                let s = Sampler::new(0, 0, i, 15, 3);
                let u = s.pair(0);
                let (z, phi) = (1.0 - 2.0 * u.x, km::TAU * u.y);
                let r = (1.0 - z * z).max(0.0).sqrt();
                let e = b.eval(km::v3(r * phi.cos(), r * phi.sin(), z));
                let k = 4.0 * std::f64::consts::PI / N as f64;
                let f = e.diffuse + e.specular;
                (0..3).for_each(|j| even[j] += [f.x, f.y, f.z][j] as f64 * k);
                density += e.pdf as f64 * k;
                let d = b.sample(s.pair(1).x, s.pair(2));
                if d.ray == 0 {
                    absorbed += 1;
                    continue;
                }
                assert!(d.pdf.is_finite() && (b.eval(d.wi).pdf / d.pdf - 1.0).abs() < 0.02, "{name}: density {} is {}", d.pdf, b.eval(d.wi).pdf);
                (0..3).for_each(|j| drawn[j] += [d.weight.x, d.weight.y, d.weight.z][j] as f64 / N as f64);
            }
            for j in 0..3 {
                assert!((even[j] - drawn[j]).abs() < 0.015, "{name}, inside {inside}: {even:?} by even directions, {drawn:?} by its own");
            }
            let kept = 1.0 - absorbed as f64 / N as f64;
            assert!((density - kept).abs() < 0.015, "{name}, inside {inside}: the density adds up to {density}, {kept} of the samples count");
        }
    }
}
/// The same for lamps: aiming at them and running into them by chance.
#[test]
fn lamps_sample_what_they_shine() {
    let shapes = [("SPHERE", LightKind::Point, AreaShape::Square), ("SPOT", LightKind::Spot, AreaShape::Square), ("SUN", LightKind::Sun, AreaShape::Square), ("SQUARE", LightKind::Area, AreaShape::Square), ("RECT", LightKind::Area, AreaShape::Rectangle), ("DISK", LightKind::Area, AreaShape::Disk), ("ELLIPSE", LightKind::Area, AreaShape::Ellipse)];
    let p = km::v3(0.3, 0.2, 0.0);
    for (name, kind, shape) in shapes {
        for distance in [1.0f32, 6.0] {
            let lamp = Light { kind, shape, energy: 10.0, size: 1.2, size_y: 0.5, shadow_soft_size: 0.4, angle: 0.6, spot_size: 1.5, spot_blend: 0.5, ..Default::default() };
            let t = Affine3A::from_translation(vec3(0.0, 0.0, distance)) * Affine3A::from_rotation_y(0.3);
            let (l, _) = lights::lamp(&EvalLight { object: "L".into(), light: Arc::new(lamp), transform: t }).unwrap();
            let (mut aimed, mut chance) = (0f64, 0f64);
            const N: u32 = 1 << 17;
            // chance: even directions in a cone around the lamp
            let axis = if l.kind == light::LIGHT_SUN { l.position } else { (l.position - p).normalize() };
            let cos = if distance > 2.0 || l.kind == light::LIGHT_SUN { 0.9 } else { 0.2 };
            let (x, y) = axis.frame();
            for i in 0..N {
                let s = Sampler::new(0, 0, i, 17, 5);
                let a = l.sample(p, s.pair(0));
                if a.pdf > 0.0 {
                    aimed += (a.radiance.x / a.pdf) as f64 / N as f64;
                    let q = l.pdf(p, a.dir, a.dist);
                    assert!((q / a.pdf - 1.0).abs() < 0.02, "{name} at {distance}: density {} is {q}", a.pdf);
                }
                let u = s.pair(1);
                let z = 1.0 - u.x * (1.0 - cos);
                let r = (1.0 - z * z).max(0.0).sqrt();
                let d = x * (r * (km::TAU * u.y).cos()) + y * (r * (km::TAU * u.y).sin()) + axis * z;
                let met = if l.kind == light::LIGHT_SUN { 0.5 * (d - l.position).length_sq() < l.sun_size } else { l.intersect(p, d, 0.0).is_some() };
                if met {
                    chance += (l.seen(d).x * km::TAU * (1.0 - cos)) as f64 / N as f64;
                }
            }
            assert!((aimed / chance - 1.0).abs() < 0.02, "{name} at {distance}: {aimed} aimed, {chance} by chance");
        }
    }
}

#[test]
fn alpha_holdouts_and_catchers() {
    let base = |material: Value, set: Value, transparent: bool| {
        scene(json!({ "size": [12, 12], "samples": 256, "transparent": transparent, "world": [0.5, 0.5, 0.5], "camera": { "location": [0, 0, 5], "target": [0, 0, 0], "data": { "lens": 80 } },
            "objects": [{ "type": "plane", "scale": [3, 3, 1], "material": material, "set": set }] }))
    };
    let black = |a: f32| json!({ "inputs": { "Base Color": [0, 0, 0, 1], "Specular IOR Level": 0.0, "Alpha": a } });
    let near = |c: [f32; 4], want: [f32; 4], what: &str| assert!((0..4).all(|k| (c[k] - want[k]).abs() < 0.01), "{what}: {c:?}, should be {want:?}");
    near(mean(&trace(&base(black(0.3), json!({}), false))), [0.35, 0.35, 0.35, 1.0], "30 % black over grey");
    near(mean(&trace(&base(black(0.3), json!({}), true))), [0.0, 0.0, 0.0, 0.3], "without background");
    near(mean(&trace(&base(black(1.0), json!({ "is_holdout": true }), false))), [0.0; 4], "a hole");
    let clear = json!({ "node": "ShaderNodeBsdfTransparent", "inputs": { "Color": [0.2, 0.6, 1.0, 1] } });
    near(mean(&trace(&base(clear, json!({}), false))), [0.1, 0.3, 0.5, 1.0], "coloured film");

    // a cube in the sun over a catcher: shadow on the left of the picture, nothing on the right
    let s = scene(json!({ "size": [24, 24], "samples": 64, "transparent": true, "camera": { "location": [0, 0, 8], "target": [0, 0, 0], "data": { "lens": 60 } },
        "lights": [{ "type": "SUN", "rotation": [0, 45, 0], "data": { "energy": 3, "angle": 0 } }],
        "objects": [{ "type": "plane", "scale": [4, 4, 1], "material": black(1.0), "set": { "is_shadow_catcher": true } }, { "type": "cube", "location": [0, 0, 2], "scale": [0.5, 0.5, 0.5], "material": black(1.0) }] }));
    let f = trace(&s);
    let (left, right) = (at(&f, 3, 12), at(&f, 20, 12));
    near(right, [0.0; 4], "catcher in the light");
    near(left, [0.0, 0.0, 0.0, 1.0], "catcher in the shade");
}

/// Shadows of half-clear and coloured things.
#[test]
fn light_through_leaves() {
    let under = |m: Value| {
        let s = json!({ "size": [8, 8], "samples": 256, "bounces": 4, "camera": { "location": [0, -2, 0.5], "target": [0, 0, 0], "data": { "lens": 200 } }, "lights": [{ "type": "SUN", "data": { "energy": PI, "angle": 0 } }],
            "objects": [{ "type": "plane", "scale": [5, 5, 1], "material": { "node": "ShaderNodeBsdfDiffuse", "inputs": { "Color": [1, 1, 1, 1] } } }, { "type": "plane", "location": [0, 0, 2], "scale": [3, 3, 1], "material": m }] });
        mean(&trace(&scene(s)))
    };
    let c = under(json!({ "inputs": { "Base Color": [0, 0, 0, 1], "Specular IOR Level": 0.0, "Alpha": 0.25 } }));
    assert!((c[0] - 0.75).abs() < 0.02, "{c:?}");
    let c = under(json!({ "node": "ShaderNodeBsdfTransparent", "inputs": { "Color": [1.0, 0.5, 0.0, 1] } }));
    assert!((c[0] - 1.0).abs() < 0.01 && (c[1] - 0.5).abs() < 0.01 && c[2] < 0.01, "{c:?}");
}

fn still() -> EvalScene {
    scene(json!({ "size": [48, 32], "samples": 4, "world": [0.4, 0.5, 0.6], "camera": { "location": [0, -6, 0], "target": [0, 0, 0], "data": { "lens": 50 } },
        "lights": [{ "type": "POINT", "location": [2, -3, 3], "data": { "energy": 200 } }],
        "objects": [{ "type": "plane", "location": [0, 0, -1], "scale": [9, 9, 1] }, { "type": "cube", "scale": [0.5, 0.5, 0.5] }, { "type": "sphere", "location": [1.5, 0, 0], "scale": [0.5, 0.5, 0.5] }] }))
}
/// Pixels that a point moves when the picture is made for `scene`.
fn moved(scene: &EvalScene, x: u32, y: u32) -> [f32; 2] {
    let f = trace(scene);
    f.motion[(y * f.width + x) as usize]
}
#[test]
fn motion_vectors() {
    // 50 mm on 36 mm: 48 pixels are 0.72 wide at distance 1; the front of the cube is 5.5 away
    let per_metre = 48.0 / (0.72 * 5.5);
    let near = |a: [f32; 2], b: [f32; 2], what: &str| assert!((a[0] - b[0]).abs() < 0.02 && (a[1] - b[1]).abs() < 0.02, "{what}: {a:?}, should be {b:?}");
    let mut s = still();
    near(moved(&s, 24, 16), [0.0, 0.0], "nothing moves");
    s.instances[1].prev_transform.translation -= Vec3A::new(0.1, 0.0, 0.05);
    near(moved(&s, 24, 16), [0.1 * per_metre, -0.05 * per_metre], "the cube moves right and up");
    near(moved(&s, 2, 2), [0.0, 0.0], "the sky does not");
    let mut s = still();
    let m = s.instances[1].mesh.clone();
    s.instances[1].prev_mesh = Some(Arc::new(RenderMesh { positions: m.positions.iter().map(|p| *p + Vec3::X * 0.2).collect::<Vec<_>>().into(), ..(*m).clone() }));
    near(moved(&s, 24, 16), [-0.1 * per_metre, 0.0], "its corners move left");
    let mut s = still();
    s.camera.as_mut().unwrap().prev_transform.translation.x -= 0.1;
    near(moved(&s, 24, 16), [-0.1 * per_metre, 0.0], "the camera moves right");
}
#[test]
fn motion_blur_smears_what_moves() {
    let s = still();
    let set = RenderSettings { samples: 32, motion_blur_steps: 8, engine: Engine::Solid, ..s.scene.render.clone() };
    let mut times = vec![];
    let mut r = Renderer::new(Device::Cpu).unwrap();
    let mut told = vec![];
    let mut at = |t: f32| {
        times.push(t);
        let mut s = s.clone();
        s.instances.truncate(2);
        s.instances[1].transform.translation.x = t - 0.5;
        Ok(Arc::new(s))
    };
    let f = r.render_motion(48, 32, &set, &mut at, &mut |p| { told.push(p); true }).unwrap();
    assert!(times.len() == 8 && times.is_sorted() && times[0] > 0.0 && times[7] < 1.0, "{times:?}");
    assert!(told.is_sorted() && told.last() == Some(&1.0), "{told:?}");
    // the middle is always covered, 0.75 m beside it half of the time
    let depth = |x: u32| f.depth[(16 * f.width * f.aux_scale * f.aux_scale + x * f.aux_scale) as usize];
    assert!(depth(24) < 6.0, "the lines belong to the middle moment");
    let across: Vec<f32> = (10..24).map(|x| at_x(&f, x)).collect();
    let steps = across.windows(2).filter(|w| (w[0] - w[1]).abs() > 1e-3).count();
    assert!(steps >= 5, "a soft edge, not a hard one: {across:?}");
    let e = r.render_motion(48, 32, &set, &mut |_| Ok(Arc::new(still())), &mut |_| false).unwrap_err().to_string();
    assert!(e.contains("cancelled"), "{e}");
}
fn at_x(f: &Frame, x: u32) -> f32 {
    at(f, x, 16)[0]
}

/// Notes what it is asked to do.
#[derive(Default)]
struct Watched {
    inner: Option<Box<dyn Backend>>,
    sent: BTreeSet<Key>,
    built: u32,
    refitted: u32,
    placed: u32,
    freed: u32,
}
impl Watched {
    fn on(&mut self) -> &mut dyn Backend {
        &mut **self.inner.get_or_insert_with(|| open(Device::Cpu).unwrap())
    }
    /// What happened since the last call: keys sent, meshes built, refitted, freed, scenes placed.
    fn news(&mut self) -> (Vec<Key>, [u32; 4]) {
        let r = (std::mem::take(&mut self.sent).into_iter().collect(), [self.built, self.refitted, self.freed, self.placed]);
        (self.built, self.refitted, self.freed, self.placed) = (0, 0, 0, 0);
        r
    }
}
impl Backend for Watched {
    fn kind(&self) -> Device {
        Device::Cpu
    }
    fn name(&self) -> String {
        "watched".into()
    }
    fn upload(&mut self, key: Key, bytes: &[u8]) -> Result<u64> {
        self.sent.insert(key);
        self.on().upload(key, bytes)
    }
    fn output(&mut self, key: Key, bytes: usize) -> Result<u64> {
        self.on().output(key, bytes)
    }
    fn download(&mut self, key: Key, out: &mut [u8]) -> Result<()> {
        self.on().download(key, out)
    }
    fn free(&mut self, key: Key) {
        self.on().free(key)
    }
    fn mesh(&mut self, id: u64, positions: &[Vec3], indices: &[[u32; 3]], refit: bool) -> Result<()> {
        if refit { self.refitted += 1 } else { self.built += 1 }
        self.on().mesh(id, positions, indices, refit)
    }
    fn free_mesh(&mut self, id: u64) {
        self.freed += 1;
        self.on().free_mesh(id)
    }
    fn scene(&mut self, instances: &[Instance]) -> Result<genga_kernel::accel::Accel> {
        self.placed += 1;
        self.on().scene(instances)
    }
    fn launch(&mut self, params: &genga_kernel::types::Params, width: u32, height: u32) -> Result<()> {
        self.on().launch(params, width, height)
    }
    fn rays(&mut self, accel: &genga_kernel::accel::Accel, rays: &[genga_kernel::accel::Ray], any: bool) -> Result<(Vec<genga_kernel::trace::Hit>, f32)> {
        self.on().rays(accel, rays, any)
    }
}
#[test]
fn sync_sends_only_what_changed() {
    let mut s = still();
    let mut d = Watched::default();
    let mut held = Synced::default();
    held.update(&mut d, &s).unwrap();
    let (first, did) = d.news();
    assert!(first.len() > 20 && did == [5, 0, 0, 1], "three meshes and the shapes of lamps: {first:?} {did:?}");
    held.update(&mut d, &s.clone()).unwrap();
    assert_eq!(d.news(), (vec![], [0; 4]), "nothing changed");

    s.instances[1].transform.translation.x += 0.1;
    held.update(&mut d, &s).unwrap();
    let (sent, did) = d.news();
    assert!(sent.len() <= 2 && did == [0, 0, 0, 1], "one object moved: {sent:?} {did:?}");

    let m = s.instances[2].mesh.clone();
    s.instances[2].mesh = Arc::new(RenderMesh { positions: m.positions.iter().map(|p| *p * 1.1).collect::<Vec<_>>().into(), ..(*m).clone() });
    s.instances[2].prev_mesh = Some(m);
    held.update(&mut d, &s).unwrap();
    let (sent, did) = d.news();
    assert!(sent.len() <= 5 && did == [0, 1, 0, 1], "one shape bent: {sent:?} {did:?}");

    Arc::make_mut(s.materials.get_mut("M1").unwrap()).pass_index = 3;
    held.update(&mut d, &s).unwrap();
    assert!(d.news().1 == [0; 4], "a material changed");
    s.lights[0].transform.translation.x += 1.0;
    held.update(&mut d, &s).unwrap();
    let (sent, did) = d.news();
    assert!(sent.len() <= 3 && did == [0, 0, 0, 1], "a lamp moved: {sent:?} {did:?}");
    s.instances.remove(1);
    held.update(&mut d, &s).unwrap();
    assert_eq!(d.news().1, [0, 0, 1, 1], "an object went away");
}

/// The viewport: something to see at once, all samples in the end, and the same light as in one go.
#[test]
fn step_by_step() {
    let s = still();
    let view = View { width: 320, height: 200, ..View::of(&s).unwrap() };
    let set = RenderSettings { preview_samples: 16, samples: 16, use_denoising: false, ..s.scene.render.clone() };
    let mut r = Renderer::new(Device::Cpu).unwrap();
    r.sync(&s).unwrap();
    r.begin(&view, &set).unwrap();
    let mut done = r.step(4.0).unwrap();
    let f = r.current().unwrap();
    assert!(f.color.iter().all(|c| c[3] > 0.99), "the first step covers everything");
    let mut steps = 1;
    while !done {
        done = r.step(4.0).unwrap();
        steps += 1;
        assert!(steps < 5000);
    }
    let a = r.current().unwrap();
    assert!((a.stats.samples - 16.0).abs() < 1e-3 && a.stats.rays > 16 * 320 * 200, "{:?}", a.stats);
    let b = r.render(&view, &set, &mut |_| true).unwrap();
    assert!(a.color.iter().zip(&b.color).all(|(a, b)| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3 * (1.0 + b[k]))), "the same picture either way");
    let e = r.render(&view, &RenderSettings { samples: 4096, ..set }, &mut |_| false).unwrap_err().to_string();
    assert!(e.contains("cancelled"), "{e}");
}
#[test]
fn another_denoiser_is_mentioned() {
    let s = still();
    let mut r = Renderer::new(Device::Cpu).unwrap();
    r.sync(&s).unwrap();
    let set = RenderSettings { use_denoising: true, denoiser: Denoiser::Optix, ..s.scene.render.clone() };
    let f = r.render(&View::of(&s).unwrap(), &set, &mut |_| true).unwrap();
    assert!(f.stats.denoiser == "built-in" && r.warnings().iter().any(|w| w.contains("OptiX denoiser")), "{:?} {:?}", f.stats, r.warnings());
    assert!(f.pixel_size[1] > 0.0);
    for denoiser in [Denoiser::Auto, Denoiser::Builtin] {
        let f = r.render(&View::of(&s).unwrap(), &RenderSettings { denoiser, ..set.clone() }, &mut |_| true).unwrap();
        assert!(f.stats.denoiser == "built-in" && r.warnings().is_empty(), "{denoiser:?} does not ask for OptiX: {:?}", r.warnings());
    }
}
/// `develop` lets the device find the ink lines; `render` and `post::finish` do it at home.
fn lines_agree(d: Device) {
    let mut s = scene(json!({ "size": [48, 32], "samples": 4, "world": [0.4, 0.5, 0.6], "camera": { "location": [0, -6, 0], "target": [0, 0, 0], "data": { "lens": 50 } },
        "lights": [{ "type": "POINT", "location": [2, -3, 3], "data": { "energy": 200 } }],
        "objects": [{ "type": "plane", "location": [0, 0, -1], "scale": [9, 9, 1], "material": { "inputs": { "Base Color": [0.6, 0.4, 0.3, 1] } } }, { "type": "cube", "rotation": [0, 0, 40], "scale": [0.5, 0.5, 0.5] }, { "type": "sphere", "location": [1.5, 0, 0], "scale": [0.5, 0.5, 0.5] }] }));
    let doc = Arc::make_mut(&mut s.scene);
    doc.render.engine = Engine::Toon;
    doc.line = LineSettings { thickness: 3.0, crease_angle: 0.6, ..Default::default() };
    let mut r = Renderer::new(d).unwrap();
    let base = View { width: 480, height: 320, ..View::of(&s).unwrap() };
    let mut blurred = base.clone();
    // the front of the cube is sharp, the floor behind it is not
    blurred.camera.focus_distance = 5.5;
    Arc::make_mut(&mut blurred.camera.camera).dof = Dof { use_dof: true, aperture_fstop: 1.0, ..Default::default() };
    // plain; without folds and materials, in the scene's own colour; through a lens; before a traced floor
    for turn in 0..4 {
        let doc = Arc::make_mut(&mut s.scene);
        (doc.line.crease, doc.line.material, doc.line.color_from_surface) = (turn != 1, turn != 1, if turn == 1 { 0.0 } else { 0.7 });
        if turn == 3 {
            let m = &mut s.materials[0];
            *m = Arc::new(Material { anime_style: AnimeStyle::Traced, ..Material::clone(m) });
        }
        let view = if turn == 2 { &blurred } else { &base };
        r.sync(&s).unwrap();
        assert_eq!(r.scene.traced, turn == 3);
        let set = s.scene.render.clone();
        let f = r.render(view, &set, &mut |_| true).unwrap();
        let ways = [None, Some((1, 90.0))];
        let ink = ways.map(|most| post::lines(&f, &s.scene, 1.0, most));
        assert_eq!(turn != 1, ink[0] != ink[1], "{turn}: folds may go, outlines stay");
        let want = post::finish(f, &s.scene, 1.0);
        let mut bare = Scene::clone(&s.scene);
        bare.line.mode = LineMode::Off;
        for _ in 0..2 {
            r.trace(view, &set, &mut |_| true).unwrap();
            let got = r.develop(&s.scene, 1.0).unwrap().0;
            assert!(got.iter().zip(want.iter()).all(|(a, b)| a.abs_diff(*b) <= 1), "{turn}: the same lines, every time");
            assert_eq!(r.beside.net.len(), 480 * 320 * r.beside.aux_scale.pow(2) as usize);
            for (most, ink) in ways.iter().zip(&ink) {
                let got = post::lines(&r.beside, &s.scene, 1.0, *most);
                assert!(got.iter().zip(ink).all(|(a, b)| a.abs_diff(*b) <= 1), "{turn}: only the lines, {most:?}");
            }
            let bare = r.develop(&bare, 1.0).unwrap().0;
            assert!(bare.iter().zip(want.iter()).filter(|(a, b)| a.abs_diff(**b) > 20).count() > 1000, "{turn}: there are lines at all");
        }
    }
    // nothing to draw lines around
    s.instances.clear();
    r.sync(&s).unwrap();
    r.trace(&base, &s.scene.render, &mut |_| true).unwrap();
    let p = r.develop(&s.scene, 1.0).unwrap().0;
    assert!(p.pixels().all(|q| (0..4).all(|k| q[k].abs_diff(p.get_pixel(0, 0)[k]) <= 2)), "an empty picture");
}
/// Media that change from place to place, where the answer is known.
fn uneven_media(d: Device) {
    let mut r = Renderer::new(d).unwrap();
    let mut look = |material: Value, more: Value| {
        // along X through a cube of 2 m, before a world of 1
        let mut objects = vec![json!({ "type": "cube", "material": material })];
        objects.extend(more.as_array().unwrap().iter().cloned());
        let s = scene(json!({ "size": [32, 32], "samples": 256, "bounces": 4, "world": [1, 1, 1], "camera": { "location": [-6, 0, 0], "target": [0, 0, 0], "data": { "type": "ORTHO", "ortho_scale": 1.6 } }, "objects": objects }));
        r.sync(&s).unwrap();
        mean(&r.render(&View { width: 32, height: 32, ..View::of(&s).unwrap() }, &s.scene.render, &mut |_| true).unwrap())
    };
    let absorb = |color: Value, density: Value| json!({ "node": "ShaderNodeVolumeAbsorption", "socket": "Volume", "inputs": { "Color": color }, "textures": { "Density": density } });
    let growing = json!({ "node": "ShaderNodeTexGradient", "output": "Fac" });
    let chequered = json!({ "node": "ShaderNodeTexChecker", "output": "Fac", "inputs": { "Scale": 8 } });
    let e = |x: f32| (-x).exp();
    let near = |got: [f32; 4], want: [f32; 3], what: &str| assert!((0..3).all(|k| (got[k] - want[k]).abs() < 0.01), "{d:?}, {what}: {got:?} instead of {want:?}");
    // from 0 to 1 over 2 m, and 1 on every other of eight pieces: 1 in all, for a medium that takes all colours alike
    near(look(absorb(json!([0, 0, 0, 1]), growing.clone()), json!([])), [e(1.0); 3], "thicker and thicker");
    near(look(absorb(json!([0, 0, 0, 1]), chequered.clone()), json!([])), [e(1.0); 3], "chequered");
    near(look(absorb(json!([0.2, 0.5, 1, 1]), growing.clone()), json!([])), [e(0.8), e(0.5), 1.0], "coloured");
    // two at one place add up, and an even one with them
    let two = json!([{ "type": "cube", "scale": [0.999, 1, 1], "material": absorb(json!([0, 0, 0, 1]), chequered) }]);
    near(look(absorb(json!([0, 0, 0, 1]), growing.clone()), two), [e(1.999); 3], "two of them");
    let even = json!([{ "type": "cube", "scale": [0.999, 1, 1], "material": { "node": "ShaderNodeVolumeAbsorption", "socket": "Volume", "inputs": { "Color": [0, 0, 0, 1], "Density": 0.5 } } }]);
    near(look(absorb(json!([0, 0, 0, 1]), growing.clone()), even), [e(1.999); 3], "an even one in it");
    // white smoke in an even white world cannot be seen, whatever its density
    let white = json!({ "node": "ShaderNodeVolumeScatter", "socket": "Volume", "inputs": { "Color": [1, 1, 1, 1] }, "textures": { "Density": growing } });
    let got = look(white, json!([]));
    assert!(got[0] > 0.8 && got[0] < 1.01, "{d:?}, white smoke: {got:?}");
}
#[test]
fn smoke_lets_the_right_light_through() {
    uneven_media(Device::Cpu);
}
#[test]
#[ignore = "needs the graphics card"]
fn smoke_on_the_graphics_card() {
    uneven_media(Device::Optix);
    uneven_media(Device::Cuda);
}

/// What only the kernel for rare things can do, alone and in fog: the cards show what the processor shows.
/// Its programs are the biggest ones, and a driver may stumble over them where all others run.
#[test]
#[ignore = "needs the graphics card"]
fn rare_things_on_the_graphics_card() {
    let open = json!({ "textures": { "Base Color": { "node": "ShaderNodeAmbientOcclusion", "output": "Color", "inputs": { "Distance": 1.0 } } } });
    // the distance changes from place to place: this question is only known while the material runs
    let late = json!({ "textures": { "Base Color": { "node": "ShaderNodeAmbientOcclusion", "output": "Color", "textures": { "Distance": { "node": "ShaderNodeTexNoise", "output": "Fac" } } } } });
    let drawn = json!({ "node": "GengaToon", "inputs": { "Color": [0.8, 0.2, 0.1, 1] } });
    let fog = json!({ "node": "ShaderNodeVolumeScatter", "inputs": { "Color": [0.8, 0.8, 0.8, 1], "Density": 0.05 } });
    for (what, material, fog) in [("occlusion", &open, None), ("occlusion, asked late", &late, None), ("drawn", &drawn, None), ("occlusion in fog", &open, Some(&fog)), ("drawn in fog", &drawn, Some(&fog))] {
        let mut j = json!({ "size": [48, 32], "samples": 256, "bounces": 3, "world": [0.4, 0.5, 0.7], "camera": { "location": [0, -5, 3], "target": [0, 0, 0.4], "data": { "lens": 50 } },
            "lights": [{ "type": "POINT", "location": [2, -2, 3], "data": { "energy": 200, "shadow_soft_size": 0.2 } }],
            "objects": [{ "type": "cube", "scale": [0.5, 0.5, 0.5], "location": [0, 0, 0.5], "material": material }, { "type": "plane", "scale": [6, 6, 1], "material": open }] });
        if let Some(f) = fog { j["world_volume"] = f.clone() }
        let s = scene(j);
        let take = |d: Device| {
            let mut r = Renderer::new(d).unwrap();
            r.sync(&s).unwrap();
            r.render(&View { width: 48, height: 32, ..View::of(&s).unwrap() }, &s.scene.render, &mut |_| true).unwrap().color
        };
        let want = take(Device::Cpu);
        for d in [Device::Cuda, Device::Optix] {
            let got = take(d);
            for block in 0..24 {
                let of = |p: &[[f32; 4]]| (0..64).map(|k| Vec3::from_slice(&p[(block / 6 * 8 + k / 8) * 48 + block % 6 * 8 + k % 8])).sum::<Vec3>() / 64.0;
                assert!(of(&got).distance(of(&want)) < 0.02, "{what}, {d:?}, {block}: {} instead of {}", of(&got), of(&want));
            }
        }
    }
}

/// Each kind of material has a kernel of its own; the processor must have them all.
#[test]
fn every_kernel_on_the_processor() {
    let ao = |more: Value| { let mut n = json!({ "node": "ShaderNodeAmbientOcclusion", "output": "Color" }); n.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); json!({ "textures": { "Base Color": n } }) };
    let plain = json!({ "inputs": { "Base Color": [1, 1, 1, 1] } });
    let skin = json!({ "inputs": { "Base Color": [1, 1, 1, 1], "Subsurface Weight": 1.0 } });
    let corners = ao(json!({ "inputs": { "Distance": 2.0 } }));
    let late = ao(json!({ "textures": { "Distance": { "node": "ShaderNodeTexNoise", "output": "Fac" } } }));
    let fog = json!({ "node": "ShaderNodeVolumeScatter", "inputs": { "Density": 0.02 } });
    // how bright the floor is right beside a wall
    let of = |material: &Value, fog: Option<&Value>| {
        let mut j = json!({ "size": [16, 16], "samples": 64, "bounces": 1, "world": [1, 1, 1], "camera": { "location": [0, -0.6, 3], "target": [0, -0.6, 0], "data": { "lens": 120 } },
            // endless fog swallows the light of the sky
            "lights": [{ "type": "POINT", "location": [0, -1.5, 2], "data": { "energy": 100, "shadow_soft_size": 0.2 } }],
            "objects": [{ "type": "plane", "scale": [6, 6, 1], "material": material }, { "type": "plane", "scale": [6, 1, 1], "location": [0, 0, 1], "rotation": [90, 0, 0], "material": plain }] });
        if let Some(f) = fog { j["world_volume"] = f.clone() }
        let s = scene(j);
        let mut r = Renderer::new(Device::Cpu).unwrap();
        r.sync(&s).unwrap();
        let c = r.render(&View { width: 16, height: 16, ..View::of(&s).unwrap() }, &s.scene.render, &mut |_| true).unwrap().color;
        c.iter().map(|c| c[0]).sum::<f32>() / c.len() as f32
    };
    let white = of(&plain, None);
    assert!(white > 0.3, "{white}");
    for (what, material, fog) in [("skin", &skin, None), ("corners", &corners, None), ("asked late", &late, None), ("fog", &plain, Some(&fog)), ("corners in fog", &corners, Some(&fog))] {
        let v = of(material, fog);
        assert!(v.is_finite() && v > 0.05, "{what}: {v}");
        // dirt in corners: darker beside the wall
        assert!(!what.starts_with("corners") || v < white * 0.9, "{what}: {v} beside a wall, {white} without the question");
    }
}

/// A leaf with a chequered pattern of holes, over a floor. The pattern lies in space: with this scale it is the
/// other way round where somebody takes a flat leaf to be at height 0 of its box instead of 0.5.
fn leaves(engine: Engine) -> EvalScene {
    let leaf = json!({ "inputs": { "Base Color": [0.1, 0.5, 0.1, 1] }, "textures": { "Alpha": { "node": "ShaderNodeTexChecker", "output": "Fac", "inputs": { "Scale": 6.2 } } } });
    let at = |k: usize| json!({ "type": "plane", "location": [0.3 * k as f32 - 0.6, 0.2 * k as f32 - 0.4, 0.5 + 0.35 * k as f32], "rotation": [20 * k, 15, 40 * k], "scale": [0.8, 0.8, 1], "material": leaf });
    let mut objects: Vec<Value> = (0..4).map(at).collect();
    objects.push(json!({ "type": "plane", "scale": [6, 6, 1] }));
    let mut s = scene(json!({ "size": [64, 48], "samples": 1024, "bounces": 6, "world": [0.4, 0.5, 0.7], "camera": { "location": [0, -5, 3], "target": [0, 0, 0.8], "data": { "lens": 50 } },
        "lights": [{ "type": "SUN", "rotation": [30, 10, 0], "data": { "energy": 3 } }], "objects": objects }));
    let r = &mut Arc::make_mut(&mut s.scene).render;
    // a path that goes through two holes ends: every hole has to be counted
    (r.engine, r.transparent_max_bounces) = (engine, 1);
    s
}
/// What is noted as solid is solid; holes are questions, so that they are counted.
#[test]
fn holes_are_found_beforehand() {
    use crate::holes::{Finder, place};
    use genga_kernel::svm;
    let s = leaves(Engine::Path);
    let mut set = shaders::ShaderSet::default();
    set.update(&s);
    let (host, info) = (set.on_host(), &set.materials[0]);
    let mesh = &s.instances[0].mesh;
    let mut finder = Finder::default();
    let h = finder.find(&host.programs(), mesh, &[info], false).expect("a leaf has holes");
    assert!(Arc::ptr_eq(&h, &finder.find(&host.programs(), mesh, &[info], false).unwrap()), "looked at once");
    let (map, level) = (&h.maps[h.index[0] as usize], h.maps[0].level);
    let (n, (lo, size), mut count) = (1u32 << level, crate::sync::texture_box(mesh), [0; 3]);
    assert_eq!((mesh.positions[0] - lo).z / size.z, 0.5, "a flat leaf is in the middle of its box");
    for k in 0..20_000u32 {
        let (mut u, mut v) = ((k as f32 * 0.754_877_7).fract(), (k as f32 * 0.569_840_3).fract());
        if u + v > 1.0 {
            (u, v) = (1.0 - u, 1.0 - v);
        }
        let (x, y) = ((u * n as f32) as u32, (v * n as f32) as u32);
        let upper = (u * n as f32).fract() + (v * n as f32).fract() > 1.0;
        let part = place(x, y, upper, level);
        let state = map.states[part as usize / 4] >> (part % 4 * 2) & 3;
        let p = mesh.indices[0].map(|i| (mesh.positions[i as usize] - lo) / size);
        let q = p[0] * (1.0 - u - v) + p[1] * u + p[2] * v;
        let t = unsafe { svm::transmittance(&host.programs(), info.shadow.unwrap(), &ShadeInput { generated: km::v3(q.x, q.y, q.z), ..ShadeInput::NEUTRAL }, &NoProbe) }.x;
        count[state as usize] += 1;
        assert!(state == 2 || (state == 1 && t == 0.0), "{u} {v}: {state}, but {t} goes through");
    }
    assert!(count[1] > 8_000, "{count:?}: most of what is solid is certain");
    // a colour that depends on the way it is looked at says nothing about holes, but holes that do cannot be known
    let glass = scene(json!({ "size": [8, 8], "objects": [{ "type": "plane", "material": { "textures": { "Alpha": { "node": "ShaderNodeLayerWeight", "output": "Facing" } } } }] }));
    set.update(&glass);
    assert!(set.materials[0].cut.is_none() && set.materials[0].shadow.is_some());
}
/// A card that knows the holes shows what one shows that asks every time.
#[test]
#[ignore = "needs the graphics card"]
fn leaves_on_the_graphics_card() {
    for engine in [Engine::Path, Engine::Toon] {
        let s = leaves(engine);
        let take = |d: Device| {
            let mut r = Renderer::new(d).unwrap();
            r.sync(&s).unwrap();
            r.render(&View { width: 64, height: 48, ..View::of(&s).unwrap() }, &s.scene.render, &mut |_| true).unwrap().color
        };
        let (a, b) = (take(Device::Cuda), take(Device::Optix));
        for block in 0..48 {
            let of = |p: &[[f32; 4]]| (0..64).map(|k| Vec3::from_slice(&p[(block / 8 * 8 + k / 8) * 64 + block % 8 * 8 + k % 8])).sum::<Vec3>() / 64.0;
            assert!(of(&a).distance(of(&b)) < 0.006, "{engine:?}, {block}: {} {}", of(&a), of(&b));
        }
    }
}

/// Two rays across a pixel see what a picture of twice the size sees with one, in the same order.
fn guides_agree(d: Device) {
    let mut s = scene(json!({ "size": [48, 32], "samples": 1, "world": [0.4, 0.5, 0.6], "camera": { "location": [1, -6, 1], "target": [0, 0, 0], "data": { "lens": 50 } },
        "objects": [{ "type": "plane", "location": [0, 0, -1], "scale": [9, 9, 1] }, { "type": "cube", "scale": [0.5, 0.5, 0.5] }, { "type": "sphere", "location": [1.5, 0, 0], "scale": [0.5, 0.5, 0.5] }] }));
    let mut r = Renderer::new(d).unwrap();
    let mut take = |engine: Engine, mode: LineMode, (width, height): (u32, u32)| {
        let doc = Arc::make_mut(&mut s.scene);
        (doc.render.engine, doc.line.mode) = (engine, mode);
        r.sync(&s).unwrap();
        r.render(&View { width, height, ..View::of(&s).unwrap() }, &s.scene.render, &mut |_| true).unwrap()
    };
    let big = take(Engine::Path, LineMode::Off, (320, 200));
    assert_eq!((big.aux_scale, big.instance_id.len()), (1, 320 * 200));
    for engine in [Engine::Path, Engine::Toon] {
        let f = take(engine, LineMode::On, (160, 100));
        assert_eq!((f.aux_scale, f.instance_id.len()), (2, 320 * 200));
        let other = (0..320 * 200).filter(|i| {
            let i = *i;
            f.instance_id[i] != big.instance_id[i] || f.material_id[i] != big.material_id[i] || (f.depth[i] - big.depth[i]).abs() > 1e-3 * big.depth[i].abs() || Vec3::from(f.normal[i]).distance(Vec3::from(big.normal[i])) > 0.01
        }).count();
        // a ray right on an edge may fall to either side
        assert!(other < 20, "{engine:?}: {other} samples see something else");
        assert!((0..4).all(|k| f.instance_id.iter().filter(|i| **i == f.instance_id[[0, 30_000, 50_000, 63_900][k]]).count() > 500), "{engine:?}: there is something to see");
    }
}
#[test]
fn sub_pixels_see_what_a_bigger_picture_sees() {
    guides_agree(Device::Cpu);
}
#[test]
#[ignore = "needs the graphics card"]
fn sub_pixels_on_the_graphics_card() {
    guides_agree(Device::Optix);
    guides_agree(Device::Cuda);
}
#[test]
fn lines_found_by_the_device() {
    lines_agree(Device::Cpu);
}
#[test]
#[ignore = "needs the graphics card"]
fn lines_found_by_the_graphics_card() {
    lines_agree(Device::Optix);
    lines_agree(Device::Cuda);
}
