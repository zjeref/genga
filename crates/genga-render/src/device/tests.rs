//! What must hold on every device. Devices that this computer does not have are skipped with a
//! message. `cargo test --release -p genga-render speed -- --ignored --nocapture` measures.

use super::*;
use genga_kernel::{accel::Ray, trace::Hit, types::{SEE_CUT, SEE_SHADOW_CLEAR}};
use rayon::prelude::*;
use std::path::{Path, PathBuf};

fn devices_here() -> Vec<(String, Box<dyn Backend>)> {
    let mut v: Vec<(String, Box<dyn Backend>)> = vec![("CPU".into(), Box::new(cpu::Cpu::default())), ("CPU without AVX2".into(), Box::new(cpu::Cpu::without_avx2()))];
    for d in [Device::Cuda, Device::Optix] {
        match open(d) {
            Ok(b) => v.push((format!("{d:?}"), b)),
            Err(e) => println!("skipped: {e}"),
        }
    }
    v
}

struct Shape {
    positions: Vec<Vec3>,
    indices: Vec<[u32; 3]>,
}
fn primitive(name: &str) -> Shape {
    let m = RenderMesh::from_mesh(&Primitive::from_name(name).unwrap().build());
    Shape { positions: m.positions.to_vec(), indices: m.indices.to_vec() }
}
/// A bumpy ball with about `n` triangles.
fn bumpy(n: usize, phase: f32) -> Shape {
    let nv = ((n / 4) as f32).sqrt() as u32;
    let nu = nv * 2;
    let mut positions = vec![];
    for j in 0..=nv {
        for i in 0..=nu {
            let (th, ph) = (j as f32 / nv as f32 * std::f32::consts::PI, i as f32 / nu as f32 * std::f32::consts::TAU);
            let r = 1.0 + 0.06 * (ph * 24.0 + phase).sin() * (th * 18.0).sin();
            positions.push(vec3(r * th.sin() * ph.cos(), r * th.sin() * ph.sin(), r * th.cos()));
        }
    }
    let indices = (0..nv)
        .flat_map(|j| (0..nu).flat_map(move |i| { let a = j * (nu + 1) + i; let b = a + nu + 1; [[a, b, a + 1], [a + 1, b, b + 1]] }))
        .collect();
    Shape { positions, indices }
}
fn v(p: Vec3) -> km::V3 {
    bvh::v3(p)
}
fn ray(o: Vec3, d: Vec3, tmin: f32, tmax: f32, mask: u32) -> Ray {
    Ray { o: v(o), tmin, d: v(d), tmax, mask, pad: [0; 3] }
}
/// Straight from the definition, in double precision.
fn brute(shapes: &[Shape], list: &[Instance], r: &Ray) -> Hit {
    let (o, d) = (glam::dvec3(r.o.x as f64, r.o.y as f64, r.o.z as f64), glam::dvec3(r.d.x as f64, r.d.y as f64, r.d.z as f64));
    let mut best = (f64::INFINITY, Hit::MISS);
    for (k, i) in list.iter().enumerate().filter(|(_, i)| i.mask as u32 & r.mask != 0) {
        let s = &shapes[i.mesh as usize];
        for (prim, t) in s.indices.iter().enumerate() {
            let [a, b, c] = t.map(|i2| i.object_to_world.transform_point3(s.positions[i2 as usize]).as_dvec3());
            let (e1, e2) = (b - a, c - a);
            let pv = d.cross(e2);
            let id = 1.0 / e1.dot(pv);
            let u = (o - a).dot(pv) * id;
            let q = (o - a).cross(e1);
            let (w, tt) = (d.dot(q) * id, e2.dot(q) * id);
            if u >= 0.0 && w >= 0.0 && u + w <= 1.0 && tt > r.tmin as f64 && tt < r.tmax as f64 && tt < best.0 {
                best = (tt, Hit { t: tt as f32, u: u as f32, v: w as f32, prim: prim as u32, instance: k as u32 });
            }
        }
    }
    best.1
}
/// The hits must be the ones found by hand, except for a few rays that graze an edge.
fn compare(name: &str, found: &[Hit], truth: &[Hit]) {
    let mut wrong = 0;
    for (a, b) in found.iter().zip(truth) {
        let same_place = (a.t - b.t).abs() <= 2e-4 * b.t.abs().max(1.0);
        let ok = if b.is_miss() || a.is_miss() { a.is_miss() == b.is_miss() } else { same_place && (a.prim != b.prim || a.instance != b.instance || (a.u - b.u).abs().max((a.v - b.v).abs()) < 5e-3) };
        wrong += !ok as usize;
        if !ok && wrong < 4 {
            println!("{name}: {a:?} should be {b:?}");
        }
    }
    let hits = truth.iter().filter(|h| !h.is_miss()).count();
    assert!(hits * 5 > truth.len(), "the test should hit something: {hits} of {}", truth.len());
    assert!(wrong * 1000 <= truth.len(), "{name}: {wrong} of {} rays are wrong", truth.len());
}

#[test]
fn hits_are_the_same_as_by_hand_everywhere() {
    let shapes = [primitive("torus"), primitive("monkey"), primitive("cube"), Shape { positions: vec![], indices: vec![] }];
    let t = Affine3A::from_scale_rotation_translation;
    let list = [
        (0, t(Vec3::ONE, Quat::IDENTITY, vec3(0.0, 0.0, 3.0)), 31),
        (0, t(vec3(1.0, 2.0, 0.5), Quat::from_rotation_x(1.0), vec3(1.0, 0.0, -2.0)), 31),
        (3, t(Vec3::ONE, Quat::IDENTITY, Vec3::ZERO), 31),                             // empty
        (1, t(vec3(-1.5, 1.5, 1.5), Quat::from_rotation_z(2.0), vec3(3.0, 0.0, 0.0)), 1), // mirrored, camera only
        (1, t(Vec3::splat(2.0), Quat::from_rotation_y(0.7), vec3(-3.0, 1.0, 0.0)), 16),
        (2, t(vec3(3.0, 3.0, 0.0), Quat::from_rotation_y(0.3), vec3(0.0, -2.0, 0.0)), 31), // squashed flat
        (2, t(vec3(0.001, 0.001, 0.001), Quat::IDENTITY, Vec3::ZERO), 31),
        (2, t(Vec3::ZERO, Quat::IDENTITY, Vec3::ZERO), 31), // hidden by scale 0
        (2, t(vec3(0.0, 0.0, 1.0), Quat::IDENTITY, Vec3::ZERO), 31),
        (2, Affine3A::from_translation(vec3(f32::NAN, 0.0, 0.0)), 31),
    ]
    .map(|(mesh, object_to_world, mask)| Instance { mesh, object_to_world, mask });
    let mut r = Rng::new(1);
    let rays: Vec<Ray> = (0..20_000)
        .map(|k| {
            let o = r.unit_vec3() * 8.0;
            let d = r.unit_vec3() * 3.0 - o;
            // also rays along the axes, short ones, long directions
            let d = if k % 10 == 0 { Vec3::AXES[k / 10 % 3] * -o[k / 10 % 3].signum() } else { d * r.range(0.1, 3.0) };
            let (o, tmax) = if k % 10 == 0 { (o * 0.3, f32::INFINITY) } else { (o, if k % 4 == 0 { 0.9 / d.length() * 8.0 } else { f32::INFINITY }) };
            ray(o, d, if k % 7 == 0 { 0.5 } else { 0.0 }, tmax, if k % 3 == 0 { 16 } else { 1 })
        })
        .collect();
    // the flat cube is hit where its two sides coincide: any of the two is right
    let truth: Vec<Hit> = rays.par_iter().map(|r| brute(&shapes, &list, r)).collect();
    for (name, mut d) in devices_here() {
        for (k, s) in shapes.iter().enumerate() {
            d.mesh(k as u64, &s.positions, &s.indices, false).unwrap();
        }
        let a = d.scene(&list).unwrap();
        compare(&name, &d.rays(&a, &rays, false).unwrap().0, &truth);
        let blocked = d.rays(&a, &rays, true).unwrap().0;
        let wrong = blocked.iter().zip(&truth).filter(|(a, b)| a.is_miss() != b.is_miss()).count();
        assert!(wrong < 20, "{name}: {wrong} shadow rays are wrong");
        // nothing there
        let a = d.scene(&[]).unwrap();
        assert!(d.rays(&a, &rays[..100], false).unwrap().0.iter().all(|h| h.is_miss()), "{name}");
        let a = d.scene(&[Instance { mesh: 3, object_to_world: Affine3A::IDENTITY, mask: 31 }]).unwrap();
        assert!(d.rays(&a, &rays[..100], false).unwrap().0.iter().all(|h| h.is_miss()), "{name}");
    }
}

/// Rays through a closed, finely divided ball: every one must hit, also those through edges and
/// corners.
#[test]
fn closed_meshes_have_no_cracks() {
    let s = bumpy(20_000, 0.0);
    let mut r = Rng::new(3);
    let rays: Vec<Ray> = (0..200_000)
        .map(|k| {
            let o = r.unit_vec3() * 0.5;
            let t = s.indices[r.index(s.indices.len())];
            let p = t.map(|i| s.positions[i as usize]);
            let target = match k % 3 { 0 => p[0], 1 => p[0].lerp(p[1], r.f32()), _ => p[1].lerp(p[2], 0.5) };
            ray(o, target - o, 0.0, f32::INFINITY, 1)
        })
        .collect();
    for (name, mut d) in devices_here() {
        d.mesh(1, &s.positions, &s.indices, false).unwrap();
        let place = Affine3A::from_scale_rotation_translation(vec3(1.0, 1.0, 1.0), Quat::IDENTITY, Vec3::ZERO);
        let a = d.scene(&[Instance { mesh: 1, object_to_world: place, mask: 1 }]).unwrap();
        let lost = d.rays(&a, &rays, false).unwrap().0.iter().filter(|h| h.is_miss()).count();
        println!("{name}: {lost} rays lost");
        assert_eq!(lost, 0, "{name}");
    }
}

#[test]
fn refitted_is_as_good_as_rebuilt() {
    let (a, b) = (bumpy(30_000, 0.0), bumpy(30_000, 2.0));
    let b = Shape { positions: b.positions.iter().map(|p| *p * vec3(1.0, 2.0, 1.0) + Vec3::Z).collect(), ..b };
    let list = [Instance { mesh: 0, object_to_world: Affine3A::from_scale(Vec3::splat(1.5)), mask: 1 }];
    let mut r = Rng::new(9);
    let rays: Vec<Ray> = (0..3000).map(|_| { let o = r.unit_vec3() * 9.0; ray(o, r.unit_vec3() * 2.0 + Vec3::Z - o, 0.0, f32::INFINITY, 1) }).collect();
    let truth: Vec<Hit> = rays.par_iter().map(|r| brute(std::slice::from_ref(&b), &list, r)).collect();
    for (name, mut d) in devices_here() {
        d.mesh(0, &a.positions, &a.indices, false).unwrap();
        d.scene(&list).unwrap();
        // several steps, as in a film, there and back
        for k in 0..40 {
            let w = (k as f32 * 0.5).sin();
            let p: Vec<Vec3> = a.positions.iter().zip(&b.positions).map(|(a, b)| a.lerp(*b, w)).collect();
            d.mesh(0, &p, &a.indices, true).unwrap();
            d.scene(&list).unwrap();
        }
        d.mesh(0, &b.positions, &b.indices, true).unwrap();
        let s = d.scene(&list).unwrap();
        compare(&name, &d.rays(&s, &rays, false).unwrap().0, &truth);
    }
}

#[test]
fn broken_meshes_are_refused_or_repaired() {
    for (name, mut d) in devices_here() {
        let e = d.mesh(0, &[Vec3::ZERO; 3], &[[0, 1, 3]], false).unwrap_err().to_string();
        assert!(e.contains("vertex 3"), "{name}: {e}");
        let p = [vec3(0.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(f32::NAN, 0.0, 0.0), vec3(f32::INFINITY, 0.0, 0.0)];
        d.mesh(0, &p, &[[0, 1, 3], [0, 4, 2], [0, 1, 2]], false).unwrap();
        let a = d.scene(&[Instance { mesh: 0, object_to_world: Affine3A::IDENTITY, mask: 1 }]).unwrap();
        let h = d.rays(&a, &[ray(vec3(0.2, 0.2, 1.0), Vec3::NEG_Z, 0.0, 10.0, 1)], false).unwrap().0[0];
        assert!(h.prim == 2 && (h.t - 1.0).abs() < 1e-6 && (h.u - 0.2).abs() < 1e-6 && (h.v - 0.2).abs() < 1e-6, "{name}: {h:?}");
        // every corner broken
        d.mesh(0, &[Vec3::NAN; 3], &[[0, 1, 2]], false).unwrap();
        let a = d.scene(&[Instance { mesh: 0, object_to_world: Affine3A::IDENTITY, mask: 1 }]).unwrap();
        assert!(d.rays(&a, &[ray(Vec3::Z, Vec3::NEG_Z, 0.0, 10.0, 1)], false).unwrap().0[0].is_miss());
    }
}

fn gpus() -> Vec<(String, Box<dyn Backend>)> {
    devices_here().into_iter().filter(|(_, d)| d.kind() != Device::Cpu).collect()
}
/// One triangle that fills the view from above.
fn one_triangle(d: &mut dyn Backend) -> Accel {
    d.mesh(0, &[vec3(-9.0, -9.0, 0.0), vec3(9.0, -9.0, 0.0), vec3(0.0, 9.0, 0.0)], &[[0, 1, 2]], false).unwrap();
    d.scene(&[Instance { mesh: 0, object_to_world: Affine3A::IDENTITY, mask: 1 }]).unwrap()
}
const DOWN: Ray = Ray { o: km::V3 { x: 0.0, y: 0.0, z: 2.0 }, tmin: 0.0, d: km::V3 { x: 0.0, y: 0.0, z: -1.0 }, tmax: f32::INFINITY, mask: 1, pad: [0; 3] };

#[test]
fn buffers_keep_what_they_are_given() {
    for (name, mut d) in devices_here() {
        for n in [0usize, 1, 5, 4096, 100_003, 7] {
            let data: Vec<u8> = (0..n).map(|k| (k * 7 + n) as u8).collect();
            assert_ne!(d.upload(1, &data).unwrap(), 0, "{name}");
            let mut back = vec![0; n];
            d.download(1, &mut back).unwrap();
            assert_eq!(back, data, "{name}");
        }
        d.output(1, 1000).unwrap();
        let mut back = vec![1u8; 1000];
        d.download(1, &mut back).unwrap();
        assert!(back.iter().all(|b| *b == 0), "{name}: output buffers start at zero");
        d.free(1);
        assert!(d.download(1, &mut back).is_err());
        d.free(1);
        d.free_mesh(77);
    }
}

/// Meshes come, move, change their triangles and go in any order.
#[test]
fn meshes_may_change_in_any_way() {
    let small = primitive("cube");
    let big = bumpy(200_000, 0.0);
    let lift = |s: &Shape, z: f32| -> Vec<Vec3> { s.positions.iter().map(|p| *p + Vec3::Z * z).collect() };
    for (name, mut d) in devices_here() {
        let top = |d: &mut Box<dyn Backend>, want: f32| {
            let a = d.scene(&[Instance { mesh: 5, object_to_world: Affine3A::IDENTITY, mask: 1 }]).unwrap();
            let h = d.rays(&a, &[Ray { o: v(vec3(0.001, 0.002, 50.0)), ..DOWN }], false).unwrap().0[0];
            assert!((50.0 - h.t - want).abs() < 1e-2, "{name}: {h:?} should be at height {want}");
        };
        // a move of something that was never there is a new mesh
        d.mesh(5, &small.positions, &small.indices, true).unwrap();
        top(&mut d, 1.0);
        for k in 0..30 {
            d.mesh(5, &lift(&small, k as f32), &small.indices, true).unwrap();
            top(&mut d, 1.0 + k as f32);
        }
        // called wrongly: other triangles, but said to have moved only
        d.mesh(5, &big.positions, &big.indices, true).unwrap();
        top(&mut d, 1.0);
        d.mesh(5, &lift(&big, 3.0), &big.indices, true).unwrap();
        top(&mut d, 4.0);
        // new and moved before anybody looked
        d.mesh(5, &small.positions, &small.indices, false).unwrap();
        d.mesh(5, &lift(&small, 7.0), &small.indices, true).unwrap();
        top(&mut d, 8.0);
        d.mesh(5, &small.positions, &small.indices, false).unwrap();
        d.free_mesh(5);
        let a = d.scene(&[Instance { mesh: 5, object_to_world: Affine3A::IDENTITY, mask: 1 }]).unwrap();
        assert!(d.rays(&a, &[DOWN], false).unwrap().0[0].is_miss(), "{name}");
    }
}

#[test]
fn many_devices_come_and_go_without_a_leak() {
    for want in [Device::Cuda, Device::Optix] {
        let Ok(first) = open(want) else { continue };
        let free = || cuda::Gpu::get().unwrap().memory().0;
        let mut before = 0;
        for k in 0..110 {
            let mut d = open(want).unwrap();
            d.output(1, 20 << 20).unwrap();
            let a = one_triangle(&mut *d);
            assert!(!d.rays(&a, &[DOWN], false).unwrap().0[0].is_miss());
            if d.kind() == Device::Optix && k % 10 == 0 {
                noise_job(&mut *d, 64, 64);
            }
            drop(d);
            if k == 9 {
                before = free();
            }
        }
        // other tests and programs use the card too, but not for ever
        let mut lost = usize::MAX;
        for _ in 0..80 {
            lost = lost.min(before.saturating_sub(free()));
            if lost < 300 << 20 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        assert!(lost < 300 << 20, "{want:?}: {} MB are gone after 100 devices", lost >> 20);
        drop(first);
    }
}

#[test]
fn a_device_can_be_prepared_in_the_background() {
    assert!(prepare(Device::Cpu, Engine::Path).unwrap());
    let here: Vec<Device> = devices().into_iter().filter(|d| d.available).map(|d| d.device).collect();
    for d in [Device::Auto, Device::Cuda, Device::Optix] {
        let r = loop {
            match prepare(d, Engine::Solid) {
                Ok(false) => std::thread::sleep(std::time::Duration::from_millis(20)),
                r => break r,
            }
        };
        assert_eq!(r.is_ok(), d == Device::Auto || here.contains(&d), "{r:?}");
    }
}

/// Fill the buffers of a small denoising job with something and run it.
fn noise_job(d: &mut dyn Backend, width: u32, height: u32) {
    for k in 1..=4 {
        d.output(k, width as usize * height as usize * 16).unwrap();
    }
    let job = DenoiseJob { width, height, color: 1, albedo: 2, normal: 3, flow: None, temporal: false, output: 4, blend: 0.0, double: false };
    assert!(d.denoise(&job).unwrap());
}

/// A picture that moves by `shift` pixels, how it would look noisy, and its guides: a tiled wall behind
/// a ball, in a soft light with a bright corner.
struct Painting {
    clean: Vec<[f32; 4]>,
    noisy: Vec<[f32; 4]>,
    albedo: Vec<[f32; 4]>,
    normal: Vec<[f32; 4]>,
}
fn painting(w: u32, h: u32, shift: f32, seed: u64) -> Painting {
    let mut p = Painting { clean: vec![], noisy: vec![], albedo: vec![], normal: vec![] };
    let mut r = Rng::new(seed);
    for y in 0..h {
        for x in 0..w {
            let at = vec2(x as f32 - shift, y as f32);
            let q = (at - vec2(w as f32, h as f32) * 0.5) / (h as f32 * 0.35);
            let (a, n) = if q.length_squared() < 1.0 {
                (vec3(0.8, 0.3, 0.2), q.extend((1.0 - q.length_squared()).sqrt()))
            } else {
                (if ((at.x / 24.0).floor() + (at.y / 24.0).floor()) as i32 & 1 == 0 { vec3(0.7, 0.7, 0.6) } else { vec3(0.1, 0.2, 0.3) }, Vec3::Z)
            };
            let light = 0.2 + 1.5 * n.dot(vec3(0.5, -0.5, 0.7)).max(0.0) + 6.0 * (-(at / 70.0).length_squared()).exp();
            let c = a * light;
            // few paths find the light: many dark pixels, some bright ones
            let noise = vec3(1.0, 1.0, 1.0) * if r.f32() < 0.25 { 4.0 * r.f32() * 2.0 } else { 0.0 };
            p.clean.push(c.extend(1.0).into());
            p.noisy.push((c * noise).extend(1.0).into());
            p.albedo.push(a.extend(1.0).into());
            p.normal.push(n.extend(0.0).into());
        }
    }
    p
}
fn difference(a: &[[f32; 4]], b: &[[f32; 4]]) -> f32 {
    let tone = |v: f32| (v / (1.0 + v)).max(0.0).sqrt();
    let sum: f64 = a.iter().zip(b).map(|(a, b)| (0..3).map(|k| (tone(a[k]) - tone(b[k])).powi(2) as f64).sum::<f64>()).sum();
    (sum / a.len() as f64 / 3.0).sqrt() as f32
}
/// Denoise a painting on an OptiX device; the result replaces the noisy picture or goes elsewhere.
fn denoised(d: &mut optix::Optix, p: &Painting, w: u32, flow: Option<f32>, blend: f32, in_place: bool) -> Vec<[f32; 4]> {
    for (k, b) in [(1, &p.noisy), (2, &p.albedo), (3, &p.normal)] {
        d.output(k, b.len() * 16).unwrap();
        d.upload(k, bytemuck::cast_slice(b)).unwrap();
    }
    d.output(4, p.noisy.len() * 16).unwrap();
    if let Some(f) = flow {
        d.upload(5, bytemuck::cast_slice(&vec![[f, 0.0]; p.noisy.len()])).unwrap();
    }
    let output = if in_place { 1 } else { 4 };
    let job = DenoiseJob { width: w, height: p.noisy.len() as u32 / w, color: 1, albedo: 2, normal: 3, flow: flow.map(|_| 5), temporal: flow.is_some(), output, blend, double: false };
    assert!(d.denoise(&job).unwrap());
    let mut out = vec![[0f32; 4]; p.noisy.len()];
    d.download(output, bytemuck::cast_slice_mut(&mut out)).unwrap();
    out
}

#[test]
fn denoising_brings_the_picture_closer_to_the_truth() {
    let mut d = match optix::Optix::new() { Ok(d) => d, Err(e) => return println!("skipped: {e}") };
    for (w, h) in [(640, 360), (101, 67), (1000, 600)] {
        let p = painting(w, h, 0.0, 1);
        let out = denoised(&mut d, &p, w, None, 0.0, false);
        let (before, after) = (difference(&p.noisy, &p.clean), difference(&out, &p.clean));
        let last = (w * (h - 1)) as usize..;
        let border = difference(&out[last.clone()], &p.clean[last]);
        println!("{w}x{h}: {before:.3} -> {after:.3}, in the last row {border:.3}");
        assert!(after < 0.1 * before && border < 2.0 * after);
        assert!(out.iter().all(|c| (c[3] - 1.0).abs() < 1e-3), "covered everywhere");
        assert!(difference(&denoised(&mut d, &p, w, None, 0.0, true), &out) < 1e-6, "in place");
        // half and half
        let half = denoised(&mut d, &p, w, None, 0.5, false);
        let wrong = half.iter().zip(&out).zip(&p.noisy).map(|((h, a), b)| (h[0] - 0.5 * (a[0] + b[0])).abs() / (1.0 + a[0] + b[0])).fold(0.0, f32::max);
        assert!(wrong < 0.01, "blend: {wrong}");
        assert!(difference(&denoised(&mut d, &p, w, None, 1.0, false), &p.noisy) < 1e-4);
    }
}

#[test]
fn tiles_do_not_show() {
    let Ok(mut whole) = optix::Optix::new() else { return };
    let mut tiled = optix::Optix::new().unwrap();
    tiled.most_denoised_at_once = 300 * 200;
    let (w, h) = (900, 500);
    let p = painting(w, h, 0.0, 5);
    for flow in [None, Some(0.0)] {
        for in_place in [false, true] {
            let (a, b) = (denoised(&mut whole, &p, w, flow, 0.0, false), denoised(&mut tiled, &p, w, flow, 0.0, in_place));
            let far = a.iter().zip(&b).map(|(a, b)| (a[0] - b[0]).abs() / (0.1 + a[0])).fold(0.0, f32::max);
            println!("tiles: {} on average, {far} at most", difference(&a, &b));
            assert!(difference(&a, &b) < 5e-3 && far < 0.3);
        }
    }
}

/// A moving picture: with the help of the last frame less changes that should not.
#[test]
fn films_do_not_flicker() {
    let Ok(mut d) = optix::Optix::new() else { return };
    let (w, h, step) = (640, 360, 3.0);
    let film: Vec<Painting> = (0..8).map(|k| painting(w, h, k as f32 * step, k)).collect();
    let run = |d: &mut optix::Optix, flow: Option<f32>| -> (f32, f32) {
        let out: Vec<_> = film.iter().map(|p| denoised(d, p, w, flow, 0.0, false)).collect();
        let moved = |a: &[[f32; 4]]| -> Vec<[f32; 4]> { (0..a.len()).map(|i| if i as u32 % w >= step as u32 { a[i - step as usize] } else { a[i] }).collect() };
        let flicker = out.windows(2).skip(2).map(|p| difference(&moved(&p[0]), &p[1])).sum::<f32>() / 5.0;
        (difference(&out[7], &film[7].clean), flicker)
    };
    let (alone, helped, wrong) = (run(&mut d, None), run(&mut d, Some(step)), run(&mut d, Some(-step)));
    println!("(error, flicker) alone {alone:.4?}, with the last frame {helped:.4?}, with wrong motion {wrong:.4?}");
    assert!(helped.1 < 0.75 * alone.1 && helped.0 < alone.0 && helped.1 < wrong.1);
}

/// Half as wide and high: every pixel is the average of four.
fn small(p: &Painting, w: u32) -> Painting {
    let w = w as usize;
    let half = |a: &[[f32; 4]]| -> Vec<[f32; 4]> {
        (0..a.len() / 4).map(|i| { let at = i / (w / 2) * 2 * w + i % (w / 2) * 2; std::array::from_fn(|k| [0, 1, w, w + 1].iter().map(|o| a[at + o][k]).sum::<f32>() * 0.25) }).collect()
    };
    Painting { clean: half(&p.clean), noisy: half(&p.noisy), albedo: half(&p.albedo), normal: half(&p.normal) }
}
/// A quarter of the pixels goes in, the whole picture comes out; motion is told in small pixels.
#[test]
fn doubling_brings_back_the_big_picture() {
    let Ok(mut d) = optix::Optix::new() else { return };
    let mut tiled = optix::Optix::new().unwrap();
    tiled.most_denoised_at_once = 4 * 200 * 200;
    // (the second size does not fill whole blocks)
    for (w, h) in [(1280, 768), (1100, 620)] {
        let step = 8.0;
        let film: Vec<Painting> = (0..5).map(|k| painting(w, h, k as f32 * step, k)).collect();
        let run = |d: &mut optix::Optix, flow: f32| {
            assert!(d.can_double(w / 2, h / 2).is_ok());
            let mut out = vec![[0f32; 4]; (w * h) as usize];
            for (k, p) in film.iter().enumerate() {
                let p = small(p, w);
                for (k, b) in [(1, &p.noisy), (2, &p.albedo), (3, &p.normal)] {
                    d.output(k, b.len() * 16).unwrap();
                    d.upload(k, bytemuck::cast_slice(b)).unwrap();
                }
                d.output(4, out.len() * 16).unwrap();
                d.upload(5, bytemuck::cast_slice(&vec![[flow, 0.0]; p.noisy.len()])).unwrap();
                assert!(d.denoise(&DenoiseJob { width: w / 2, height: h / 2, color: 1, albedo: 2, normal: 3, flow: Some(5), temporal: k > 0, output: 4, blend: 0.0, double: true }).unwrap());
            }
            d.download(4, bytemuck::cast_slice_mut(&mut out)).unwrap();
            out
        };
        let truth = &film[4].clean;
        let plain: Vec<[f32; 4]> = { let s = small(&film[4], w); (0..truth.len()).map(|i| s.clean[i / w as usize / 2 * (w as usize / 2) + i % w as usize / 2]).collect() };
        let [right, double, wrong] = [step / 2.0, step, -step].map(|f| difference(&run(&mut d, f), truth));
        let (a, b) = (run(&mut d, step / 2.0), run(&mut tiled, step / 2.0));
        let last = (w * (h - 1)) as usize..;
        println!("{w}x{h}: error {right:.4}, with twice the motion {double:.4}, with the wrong motion {wrong:.4}; clean small pixels {:.4}; last row {:.4}; tiles {:.4}", difference(&plain, truth), difference(&a[last.clone()], &truth[last.clone()]), difference(&a, &b));
        assert!(right < double && right < wrong && right < 0.06);
        assert!(difference(&a[last.clone()], &truth[last]) < 3.0 * right && difference(&a, &b) < 0.01);
        assert!(a.iter().all(|c| (c[3] - 1.0).abs() < 1e-2), "covered everywhere");
    }
}

/// Whoever does not get the AI denoiser hears why, also through the renderer.
#[test]
fn no_denoiser_without_a_reason() {
    let optix = devices().swap_remove(0);
    for (name, mut d) in devices_here() {
        (1..=4).for_each(|k| _ = d.output(k, 64 * 64 * 16).unwrap());
        let job = DenoiseJob { width: 64, height: 64, color: 1, albedo: 2, normal: 3, flow: None, temporal: false, output: 4, blend: 0.0, double: false };
        match d.denoise(&job) {
            Ok(done) => assert!(done && optix.available && d.kind() != Device::Cpu, "{name}"),
            Err(e) => {
                println!("{name}: {e}");
                assert!(matches!(e, Error::Unsupported(_)) && (d.kind() == Device::Cpu || !optix.available), "{name}: {e}");
                assert!(optix.reason.as_ref().is_none_or(|why| e.to_string().contains(why)), "{name}: {e}");
            }
        }
    }
    let scene = still_life();
    for (device, denoiser) in [Device::Cpu, Device::Cuda, Device::Optix].into_iter().flat_map(|d| [Denoiser::Auto, Denoiser::Optix, Denoiser::Builtin].map(|n| (d, n))) {
        let Ok(mut r) = crate::Renderer::new(device) else { continue };
        r.sync(&scene).unwrap();
        let view = crate::View { width: 32, height: 32, ..crate::View::of(&scene).unwrap() };
        r.render(&view, &RenderSettings { samples: 1, use_denoising: true, denoiser, ..Default::default() }, &mut |_| true).unwrap();
        // AUTO takes what there is; `Stats::denoiser` names it
        let expected = denoiser == Denoiser::Optix && (device == Device::Cpu || !optix.available);
        assert_eq!(r.warnings().iter().any(|w| w.contains("AI denoiser")), expected, "{device:?} {denoiser:?}: {:?}", r.warnings());
    }
}
/// A device that did not start says so in the list of devices.
#[test]
fn a_refusal_is_remembered() {
    let _quiet = open(Device::Optix);
    let list = devices();
    for (d, r) in [(&list[0], open(Device::Optix)), (&list[1], open(Device::Cuda))] {
        assert_eq!(d.available, r.is_ok(), "{d:?}");
        assert!(r.err().is_none_or(|e| e.to_string().contains(d.reason.as_ref().unwrap()) || d.reason.as_ref().unwrap().contains(&e.to_string())));
    }
}

/// Pixels that are not numbers must not spread.
#[test]
fn a_broken_pixel_stays_alone() {
    let Ok(mut d) = optix::Optix::new() else { return };
    let mut p = painting(640, 360, 0.0, 2);
    let good = denoised(&mut d, &p, 640, None, 0.0, false);
    p.noisy[640 * 100 + 200] = [f32::NAN; 4];
    p.noisy[640 * 200 + 400][1] = f32::INFINITY;
    let out = denoised(&mut d, &p, 640, None, 0.0, false);
    let bad = out.iter().zip(&good).filter(|(a, b)| !((a[0] - b[0]).abs() < 0.2 * (0.1 + b[0]))).count();
    assert!(bad < 100 && out.iter().flatten().all(|x| x.is_finite()), "{bad} pixels are wrong");
}

/// A few objects, a lamp and the sky.
fn still_life() -> EvalScene {
    use std::sync::Arc;
    let (eye, target) = (vec3(3.0, -5.0, 2.5), vec3(0.0, 0.0, 0.7));
    let t = Affine3A::from_rotation_translation(look_rotation(target - eye), eye);
    let mut scene = EvalScene { camera: Some(EvalCamera { object: "Camera".into(), camera: Arc::new(Camera::default()), transform: t, prev_transform: t, focus_distance: 5.0 }), ..Default::default() };
    scene.world = Some(Arc::new(World { node_tree: NodeTree::world_color([0.5, 0.7, 1.0], 0.5), ..Default::default() }));
    for (k, (name, at, size)) in [("plane", Vec3::ZERO, 5.0), ("monkey", vec3(0.0, 0.0, 1.0), 1.0), ("torus", vec3(-1.8, 0.4, 0.4), 0.8), ("cube", vec3(1.8, 0.8, 0.5), 0.5)].into_iter().enumerate() {
        let t = Affine3A::from_scale_rotation_translation(Vec3::splat(size), Quat::from_rotation_z(k as f32 * 0.4), at);
        let mesh = Arc::new(RenderMesh::from_mesh(&Primitive::from_name(name).unwrap().build()));
        scene.instances.push(EvalInstance {
            object: name.into(), mesh, transform: t, prev_transform: t, prev_mesh: None, materials: vec![Some(name.to_string())].into(), visibility: Visibility::ALL, color: [1.0; 4],
            random: 0.0, pass_index: 0, display_type: DisplayType::default(), particle_age: -1.0,
        });
        scene.materials.insert(name.into(), Arc::new(Material::simple([0.8 - 0.2 * k as f32, 0.4, 0.2 + 0.2 * k as f32], (k == 2) as u32 as f32, 0.3)));
    }
    let lamp = vec3(2.0, -2.0, 4.0);
    scene.lights.push(EvalLight { object: "Lamp".into(), light: Arc::new(Light { energy: 300.0, shadow_soft_size: 0.3, ..Light::new(LightKind::Point) }), transform: Affine3A::from_translation(lamp) });
    scene
}
/// With the whole renderer.
#[test]
fn every_device_paints_the_same_picture() {
    let scene = still_life();
    let (w, h) = (160u32, 96u32);
    let settings = RenderSettings { samples: 32, use_denoising: false, use_adaptive_sampling: false, resolution_x: w, resolution_y: h, ..Default::default() };
    let mut first: Option<Vec<[f32; 4]>> = None;
    for device in [Device::Cpu, Device::Cuda, Device::Optix] {
        let mut r = match crate::Renderer::new(device) { Ok(r) => r, Err(e) => { println!("skipped: {e}"); continue } };
        r.sync(&scene).unwrap();
        let view = crate::View { width: w, height: h, ..crate::View::of(&scene).unwrap() };
        let c = r.render(&view, &settings, &mut |_| true).unwrap().color;
        let Some(cpu) = &first else { first = Some(c); continue };
        // the same random numbers: most pixels agree, few paths take another turn at an edge
        let far = c.iter().zip(cpu).filter(|(a, b)| (0..3).any(|k| (a[k] - b[k]).abs() > 0.02 * (0.1 + b[k]))).count();
        println!("{device:?}: {far} of {} pixels differ, {:.4} on average", c.len(), difference(&c, cpu));
        assert!(far * 20 < c.len() && difference(&c, cpu) < 0.01, "{device:?}");
    }
}

/// With [`RenderSettings::upscale`] a quarter of the rays makes nearly the same picture, in full size and with
/// all its buffers; where that cannot be done every pixel is traced.
#[test]
fn upscaled_pictures_look_the_same() {
    let scene = still_life();
    let (w, h) = (480u32, 288u32);
    let take = |device: Device, w: u32, h: u32, samples: u32, upscale: Upscale| {
        let mut r = crate::Renderer::new(device).ok()?;
        r.sync(&scene).unwrap();
        let view = crate::View { width: w, height: h, ..crate::View::of(&scene).unwrap() };
        let set = RenderSettings { samples, upscale, use_adaptive_sampling: false, ..Default::default() };
        let f = r.render(&view, &set, &mut |_| true).unwrap();
        r.trace(&view, &set, &mut |_| true).unwrap();
        let (image, _) = r.develop(&scene.scene, 1.0).unwrap();
        assert_eq!(image.dimensions(), (w, h));
        let n = (w * h) as usize;
        assert_eq!((f.width, f.height, f.color.len(), f.albedo.len(), f.motion.len(), f.normal.len(), f.depth.len()), (w, h, n, n, n, n, n));
        Some((f, r.warnings()))
    };
    let Some((clean, _)) = take(Device::Optix, w, h, 1024, Upscale::Off) else { return };
    let (quick, notes) = take(Device::Optix, w, h, 128, Upscale::On).unwrap();
    println!("upscaled: {:.4} away from the clean picture with {} instead of {} million rays", difference(&quick.color, &clean.color), quick.stats.rays / 1_000_000, clean.stats.rays / 1_000_000);
    assert!(quick.stats.denoiser == "OptiX, upscaled" && notes.is_empty(), "{} {notes:?}", quick.stats.denoiser);
    assert!(quick.stats.rays * 100 < clean.stats.rays && difference(&quick.color, &clean.color) < 0.03);
    // single pictures only when asked; not with an odd number of pixels, not without the card
    assert_eq!(take(Device::Optix, w, h, 8, Upscale::Auto).unwrap().0.stats.denoiser, "OptiX");
    assert_eq!(take(Device::Optix, w + 1, h, 8, Upscale::On).unwrap().0.stats.denoiser, "OptiX");
    let (f, notes) = take(Device::Cpu, 160, 128, 8, Upscale::On).unwrap();
    assert!(f.stats.denoiser == "built-in" && notes.is_empty(), "{notes:?}");
}

/// A picture is cut into strips as time allows, and a slow moment cuts it differently. Once the ink lines
/// above the last strip were lost that way.
#[test]
fn the_same_picture_twice() {
    let mut scene = still_life();
    let view = crate::View { width: 160, height: 90, ..crate::View::of(&scene).unwrap() };
    for (engine, samples) in [(Engine::Toon, 4), (Engine::Path, 2)] {
        let s = std::sync::Arc::make_mut(&mut scene.scene);
        s.line.mode = LineMode::On;
        s.render = RenderSettings { engine, samples, use_denoising: false, use_adaptive_sampling: false, ..Default::default() };
        let mut first: Option<(Vec<f32>, Vec<u8>)> = None;
        for pace in [0.0, 1.0, 3e5, 40.0] {
            let mut r = crate::Renderer::new(Device::Cpu).unwrap();
            r.sync(&scene).unwrap();
            for turn in 0..2 {
                r.set_pace(pace);
                let f = r.render(&view, &scene.scene.render, &mut |_| true).unwrap();
                let now = (f.depth.clone(), crate::post::finish(f, &scene.scene, 1.0).into_raw());
                let first = first.get_or_insert_with(|| now.clone());
                assert!(first.0 == now.0 && first.1 == now.1, "{engine:?} at pace {pace}, turn {turn}: another picture");
            }
        }
        // and there are lines to lose: the first row of the monkey's outline
        assert!(first.unwrap().0.iter().any(|d| d.is_finite()));
    }
}
#[test]
fn pictures_of_any_size() {
    let scene = still_life();
    for device in [Device::Cpu, Device::Cuda, Device::Optix] {
        let Ok(mut r) = crate::Renderer::new(device) else { continue };
        r.sync(&scene).unwrap();
        for (width, height) in [(1, 1), (3, 200), (200, 3), (64, 64), (333, 77), (65, 63), (1, 1)] {
            let view = crate::View { width, height, ..crate::View::of(&scene).unwrap() };
            let denoiser = if device == Device::Cpu { Denoiser::Builtin } else { Denoiser::Auto };
            let settings = RenderSettings { samples: 2, use_denoising: true, denoiser, resolution_x: width, resolution_y: height, ..Default::default() };
            let c = r.render(&view, &settings, &mut |_| true).unwrap().color;
            assert_eq!(c.len() as u32, width * height);
            assert!(c.iter().flatten().all(|x| x.is_finite() && *x >= 0.0) && c.iter().any(|c| c[1] > 0.0), "{device:?} {width}x{height}");
        }
        assert!(r.warnings().is_empty(), "{device:?}: {:?}", r.warnings());
    }
}

/// Far away, tiny, huge: at least nothing breaks, and what is reasonable is hit.
#[test]
fn extreme_places_and_sizes() {
    let s = primitive("cube");
    for (name, mut d) in devices_here() {
        d.mesh(0, &s.positions, &s.indices, false).unwrap();
        let far: Vec<Vec3> = s.positions.iter().map(|p| *p * 1e30).collect();
        d.mesh(1, &far, &s.indices, false).unwrap();
        for (scale, at, must) in [(1.0, 1e5, true), (1e-5, 0.0, true), (1e6, 0.0, true), (1.0, 1e12, false), (1e18, 1e18, false), (1e-25, 0.0, false)] {
            let place = Affine3A::from_scale_rotation_translation(Vec3::splat(scale), Quat::IDENTITY, Vec3::X * at);
            let a = d.scene(&[Instance { mesh: 0, object_to_world: place, mask: 1 }, Instance { mesh: 1, object_to_world: Affine3A::from_translation(Vec3::splat(9e30)), mask: 1 }]).unwrap();
            let h = d.rays(&a, &[ray(vec3(at + 0.3 * scale, 0.2 * scale, 5.0 * scale), Vec3::NEG_Z, 0.0, f32::INFINITY, 1)], false).unwrap().0[0];
            assert!(!must || (h.t / scale - 4.0).abs() < 0.01, "{name}: size {scale} at {at}: {h:?}");
        }
        // rays that are not numbers find nothing, but come back
        let a = d.scene(&[Instance { mesh: 0, object_to_world: Affine3A::IDENTITY, mask: 1 }]).unwrap();
        let mut broken = vec![ray(Vec3::Z, Vec3::ZERO, 0.0, 1.0, 1), ray(Vec3::splat(1e30), Vec3::splat(1e30), 0.0, f32::INFINITY, 1)];
        for x in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            broken.extend([(vec3(x, 0.0, 9.0), Vec3::NEG_Z), (Vec3::splat(x), Vec3::NEG_Z), (Vec3::Z * 9.0, vec3(x, 0.0, -1.0)), (Vec3::Z * 9.0, Vec3::splat(x))].map(|(o, v)| ray(o, v, 0.0, 99.0, 1)));
            broken.push(ray(Vec3::Z * 9.0, Vec3::NEG_Z, f32::NAN, 99.0, 1));
            broken.push(ray(Vec3::Z * 9.0, Vec3::NEG_Z, 0.0, f32::NAN, 1));
        }
        for any in [false, true] {
            let hits = d.rays(&a, &broken, any).unwrap().0;
            assert!(hits.iter().all(|h| h.is_miss()), "{name}: {hits:?}");
        }
        assert!(!d.lost(), "{name}");
    }
}

#[test]
fn several_threads_and_devices_at_once() {
    let s = bumpy(20_000, 0.0);
    std::thread::scope(|scope| {
        for t in 0..6 {
            let s = &s;
            scope.spawn(move || {
                for k in 0..8 {
                    let Ok(mut d) = open([Device::Optix, Device::Cuda, Device::Cpu][(t + k) % 3]) else { continue };
                    let place = Affine3A::from_translation(Vec3::Z * t as f32);
                    d.mesh(0, &s.positions, &s.indices, false).unwrap();
                    let a = d.scene(&[Instance { mesh: 0, object_to_world: place, mask: 1 }]).unwrap();
                    // made on one thread, used on another
                    let a = Shared(a);
                    let work = move || {
                        let a = a;
                        (d.rays(&a.0, &[Ray { o: v(vec3(0.001, 0.0, 9.0)), ..DOWN }; 500], false).unwrap().0, d)
                    };
                    let (h, d) = std::thread::scope(|inner| inner.spawn(work).join().unwrap());
                    assert!(h.iter().all(|h| (h.t - (8.0 - t as f32)).abs() < 1e-2), "{:?}", h[0]);
                    drop(d);
                }
            });
        }
    });
}
#[derive(Clone, Copy)]
struct Shared(Accel);
unsafe impl Send for Shared {}

#[test]
fn a_full_card_says_what_to_do() {
    for (name, mut d) in gpus() {
        let e = d.output(1, 500 << 30).unwrap_err().to_string();
        assert!(e.contains("out of memory: needs 500.0 GB") && e.contains("lower the resolution"), "{name}: {e}");
        assert!(!d.lost());
        // and goes on as if nothing had happened
        let a = one_triangle(&mut *d);
        assert!(!d.rays(&a, &[DOWN], false).unwrap().0[0].is_miss());
    }
}

/// No room for the structures: once there is, the same call works, nothing has to be sent again.
#[test]
#[ignore = "fills the card; run alone"]
fn a_scene_can_be_tried_again() {
    for (name, mut d) in gpus() {
        let s = bumpy(60_000, 0.0);
        (0..100).for_each(|k| d.mesh(k, &s.positions, &s.indices, false).unwrap());
        // take everything there is
        let mut hog = open(d.kind()).unwrap();
        let mut key = 0;
        for size in [1 << 30, 128 << 20, 16 << 20, 2 << 20, 1 << 18] {
            while hog.output(key, size).is_ok() && key < 5000 {
                key += 1;
            }
        }
        let list: Vec<_> = (0..100).map(|k| Instance { mesh: k, object_to_world: Affine3A::from_translation(Vec3::X * 3.0 * k as f32), mask: 1 }).collect();
        let e = d.scene(&list).map(|_| ()).unwrap_err().to_string();
        println!("{name}: {e}");
        assert!(e.contains("out of memory"));
        drop(hog);
        let a = d.scene(&list).unwrap();
        let rays: Vec<Ray> = (0..100).map(|k| Ray { o: v(vec3(3.0 * k as f32 + 0.001, 0.0, 9.0)), ..DOWN }).collect();
        assert!(d.rays(&a, &rays, false).unwrap().0.iter().enumerate().all(|(k, h)| h.instance == k as u32), "{name}");
    }
}

/// A program that reads a wrong address kills everything in the process that is on the card, and the
/// driver never gives the card back to this process. That must be said, and the CPU goes on.
#[test]
#[ignore = "disturbs the other tests; run alone"]
fn a_crash_on_the_card_is_survived() {
    let Ok(mut d) = open(Device::Cuda) else { return };
    let mut other = open(Device::Optix).or_else(|_| open(Device::Cuda)).unwrap();
    let mut a = one_triangle(&mut *d);
    (a.nodes, a.instances) = (0x10, 0x10 as _);
    let e = d.rays(&a, &[DOWN; 1000], false).map(|h| h.0[0]).unwrap_err();
    println!("{e}");
    assert!(d.lost() && other.lost());
    assert!(other.upload(1, &[1, 2, 3]).is_err());
    drop((d, other));
    for want in [Device::Cuda, Device::Optix] {
        // some driver may be kinder one day
        let Err(e) = open(want) else { continue };
        println!("{want:?}: {e}");
        assert!(e.to_string().contains("restart the program"), "{e}");
        assert!(devices().iter().any(|l| l.device == want && !l.available && l.reason.as_ref().unwrap().contains("restart")));
    }
    let mut d = open(Device::Auto).unwrap();
    let a = one_triangle(&mut *d);
    assert!(!d.rays(&a, &[DOWN], false).unwrap().0[0].is_miss());
}

/// Processor time of this process in milliseconds, to 10 ms.
fn cpu_time() -> f32 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let f: Vec<f32> = s.rsplit(')').next().unwrap().split_whitespace().skip(1).map(|x| x.parse().unwrap_or(0.0)).collect();
    f.get(10).zip(f.get(11)).map_or(0.0, |(a, b)| (a + b) * 10.0)
}
struct Scene {
    name: &'static str,
    shapes: Vec<Shape>,
    list: Vec<Instance>,
    /// camera rays and the bounces of a path tracer
    rays: Vec<(&'static str, Vec<Ray>)>,
}
fn typical_scenes() -> Vec<Scene> {
    let many: Vec<Instance> = (0..10_000).map(|k| {
        let mut r = Rng::new(k);
        Instance { mesh: 0, object_to_world: Affine3A::from_scale_rotation_translation(Vec3::splat(r.range(0.5, 1.5)), Quat::from_rotation_z(r.f32() * 6.0), vec3((k % 100) as f32 * 2.5, (k / 100) as f32 * 2.5, r.f32() * 3.0)), mask: 31 }
    }).collect();
    // a room: walls, and things in it
    let mut room = vec![Instance { mesh: 1, object_to_world: Affine3A::from_scale(Vec3::splat(5.0)), mask: 31 }];
    let mut r = Rng::new(4);
    for k in 0..60 {
        let at = vec3(r.range(-4.0, 4.0), r.range(-4.0, 4.0), r.range(-4.5, 0.0));
        room.push(Instance { mesh: 2 + k % 3, object_to_world: Affine3A::from_scale_rotation_translation(Vec3::splat(r.range(0.2, 0.8)), Quat::from_rotation_y(r.f32() * 6.0), at), mask: 31 });
    }
    let one = vec![Instance { mesh: 0, object_to_world: Affine3A::IDENTITY, mask: 31 }];
    let mut v = vec![];
    for (name, shapes, list, eye, target) in [
        ("1M triangles", vec![bumpy(1_000_000, 0.0)], one, vec3(0.0, -3.0, 0.5), Vec3::ZERO),
        ("10k instances", vec![bumpy(20_000, 0.0)], many, vec3(-10.0, -20.0, 40.0), vec3(125.0, 125.0, 0.0)),
        ("room", vec![primitive("cube"), primitive("cube"), primitive("monkey"), bumpy(100_000, 0.0), primitive("torus")], room, vec3(-4.0, -4.0, 1.0), vec3(1.0, 1.0, -3.0)),
    ] {
        let mut cpu = cpu::Cpu::default();
        for (k, s) in shapes.iter().enumerate() {
            cpu.mesh(k as u64, &s.positions, &s.indices, false).unwrap();
        }
        let a = cpu.scene(&list).unwrap();
        let q = look_rotation(target - eye);
        let camera = (0..1920 * 1080).map(|k| ray(eye, q * vec3((k % 1920) as f32 / 960.0 - 1.0, 0.5625 - (k / 1920) as f32 / 960.0, -1.6).normalize(), 0.0, f32::INFINITY, 1)).collect();
        let mut rays: Vec<(&str, Vec<Ray>)> = vec![("camera", camera)];
        for name in ["bounce 1", "bounce 2"] {
            let last = &rays.last().unwrap().1;
            let hits = cpu.rays(&a, last, false).unwrap().0;
            let next = hits.par_iter().zip(last).enumerate().filter(|(_, (h, _))| !h.is_miss()).map(|(k, (h, r))| {
                let (i, d) = (&list[h.instance as usize], vec3(r.d.x, r.d.y, r.d.z));
                let s = &shapes[i.mesh as usize];
                let p = s.indices[h.prim as usize].map(|c| i.object_to_world.transform_point3(s.positions[c as usize]));
                let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or(Vec3::Z);
                let n = if n.dot(d) > 0.0 { -n } else { n };
                let mut rng = Rng::new(k as u64);
                let at = vec3(r.o.x, r.o.y, r.o.z) + d * h.t + n * 1e-3;
                ray(at, (n * 1.001 + rng.unit_vec3()).normalize(), 0.0, f32::INFINITY, 2)
            }).collect();
            rays.push((name, next));
        }
        v.push(Scene { name, shapes, list, rays });
    }
    v
}

/// Rays per second. For the CPU also nanoseconds per ray on one core, which does not depend on what
/// else the computer does. `GENGA_ONLY=Optix`: one device.
#[test]
#[ignore = "takes a while; run with --release"]
fn speed() {
    for s in typical_scenes() {
        let only = std::env::var("GENGA_ONLY").unwrap_or_default();
        for (device, mut d) in devices_here().into_iter().filter(|(n, _)| n.starts_with(&only)) {
            let mut line = format!("{:14} {device:17}", s.name);
            for (name, refit) in [("build", false), ("refit", true)] {
                let start = std::time::Instant::now();
                for (k, s) in s.shapes.iter().enumerate() {
                    d.mesh(k as u64, &s.positions, &s.indices, refit).unwrap();
                }
                line += &format!("{name}{:6.1} ms, ", start.elapsed().as_secs_f32() * 1e3);
            }
            let start = std::time::Instant::now();
            let a = d.scene(&s.list).unwrap();
            line += &format!("instances {:5.1} |", start.elapsed().as_secs_f32() * 1e3);
            for (name, rays) in &s.rays {
                line += &format!(" {name}");
                for any in [false, true] {
                    // a card needs a moment to raise its clock
                    let (start, cpu, mut n) = (std::time::Instant::now(), cpu_time(), 0);
                    let mut best = f32::INFINITY;
                    while start.elapsed().as_secs_f32() < 0.6 {
                        best = best.min(d.rays(&a, rays, any).unwrap().1);
                        n += rays.len();
                    }
                    line += &format!("{} {:.0} M/s", if any { ", shadow" } else { "" }, rays.len() as f32 / best / 1e3);
                    if d.kind() == Device::Cpu {
                        line += &format!(" ({:.0} ns)", (cpu_time() - cpu) * 1e6 / n as f32);
                    }
                }
                line += " |";
            }
            println!("{line}");
        }
    }
}

/// Which CUDA kernel is faster? `GENGA_PTX="a.ptx b.ptx"`. They take turns, because the clock of a
/// laptop card changes all the time.
#[test]
#[ignore = "for tuning"]
fn compare_kernels() {
    let Ok(files) = std::env::var("GENGA_PTX") else { return };
    let files: Vec<&str> = files.split_whitespace().collect();
    let mut total = vec![0.0; files.len()];
    for s in typical_scenes() {
        let mut d = cuda::Cuda::new().unwrap();
        for (k, s) in s.shapes.iter().enumerate() {
            d.mesh(k as u64, &s.positions, &s.indices, false).unwrap();
        }
        let a = d.scene(&s.list).unwrap();
        let kernels: Vec<_> = files.iter().map(|f| d.compile(&std::fs::read_to_string(f).unwrap())).collect();
        for (name, rays) in &s.rays {
            for any in [false, true] {
                let mut times = vec![vec![]; files.len()];
                for _ in 0..20 {
                    for (f, t) in kernels.iter().zip(&mut times) {
                        d.use_kernel(*f);
                        t.push((0..3).map(|_| d.rays(&a, rays, any).unwrap().1).fold(f32::INFINITY, f32::min));
                    }
                }
                let mut line = format!("{:14} {name} {}", s.name, if any { "shadow" } else { "      " });
                for (k, (t, sum)) in times.iter().zip(&mut total).enumerate() {
                    let mut ratio: Vec<f32> = t.iter().zip(&times[0]).map(|(a, b)| b / a).collect();
                    ratio.sort_by(f32::total_cmp);
                    *sum += ratio[10].ln() / 18.0;
                    let best = t.iter().copied().fold(f32::INFINITY, f32::min);
                    line += &format!(" | {}: x{:.2} {:4.0} M/s", k + 1, ratio[10], rays.len() as f32 / best / 1e3);
                }
                println!("{line}");
            }
        }
    }
    println!("overall {:.3?}", total.iter().map(|t: &f32| t.exp()).collect::<Vec<_>>());
}

/// The card counts the parts of a triangle as `holes::place` says, and a quick ray stops only where it is certain.
#[test]
#[ignore = "needs the graphics card"]
fn holes_are_where_they_belong() {
    use crate::holes::{Holes, Map, place};
    let mut d = optix::Optix::new().unwrap();
    for level in [1u32, 2, 5, 8] {
        let n = 1u32 << level;
        let mut states = vec![0u8; (1usize << (2 * level)).div_ceil(4)];
        let state = |k: u32| (k.wrapping_mul(0x9e37_79b9) >> 16) % 3;
        (0..1u32 << (2 * level)).for_each(|k| states[k as usize / 4] |= (state(k) as u8) << (k % 4 * 2));
        d.holes(7, Some(Arc::new(Holes { maps: vec![Arc::new(Map { level, states })], index: vec![0] })));
        d.mesh(7, &[Vec3::ZERO, Vec3::X, Vec3::Y], &[[0, 1, 2]], false).unwrap();
        let accel = d.scene(&[Instance { mesh: 7, object_to_world: Affine3A::IDENTITY, mask: SEE_SHADOW_CLEAR as u8 }]).unwrap();
        let (mut rays, mut quick, mut truth) = (vec![], vec![], vec![]);
        for y in 0..n {
            for x in 0..n - y {
                for upper in [false, true] {
                    if upper && x + y + 2 > n {
                        continue;
                    }
                    let c = if upper { 2.0 / 3.0 } else { 1.0 / 3.0 };
                    let o = vec3((x as f32 + c) / n as f32, (y as f32 + c) / n as f32, 1.0);
                    rays.push(ray(o, -Vec3::Z, 0.0, 9.0, SEE_SHADOW_CLEAR));
                    quick.push(ray(o, -Vec3::Z, 0.0, 9.0, SEE_CUT));
                    truth.push(state(place(x, y, upper, level)));
                }
            }
        }
        let (hits, _) = d.rays(&accel, &rays, false).unwrap();
        let (stops, _) = d.rays(&accel, &quick, true).unwrap();
        let wrong = (0..truth.len()).filter(|i| hits[*i].is_miss() != (truth[*i] == 0) || stops[*i].is_miss() != (truth[*i] != 1)).count();
        assert_eq!(wrong, 0, "level {level}: {wrong} of {} parts", truth.len());
    }
}

#[test]
fn gpu_kernels_are_built_from_these_sources() {
    fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() { collect(&e.path(), out) } else if e.path().extension().is_some_and(|x| x == "rs") { out.push(e.path()) }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = vec![];
    collect(&crates.join("genga-kernel/src"), &mut files);
    collect(&crates.join("genga-kernel-gpu/src"), &mut files);
    files.sort_by_key(|p| p.to_string_lossy().into_owned());
    let all: Vec<u8> = files.iter().flat_map(|f| std::fs::read(f).unwrap()).collect();
    // POSIX cksum
    let step = |crc: u32, b: u8| (0..8).fold(crc ^ (b as u32) << 24, |c, _| if c >> 31 != 0 { c << 1 ^ 0x04c1_1db7 } else { c << 1 });
    let mut crc = all.iter().fold(0, |c, b| step(c, *b));
    let mut n = all.len();
    while n > 0 {
        crc = step(crc, n as u8);
        n >>= 8;
    }
    let stored = std::fs::read_to_string(crates.join("genga-render/kernels/sources.cksum")).unwrap();
    assert_eq!(stored.trim(), (!crc).to_string(), "genga-kernel changed since the GPU kernels were built: run tools/build-kernel.sh");
}

/// The state of a ray belongs into registers. A closure that is called in two places is enough for the
/// compiler to put all of it into memory: slow, and OptiX then fails with a wrong address.
#[test]
fn rays_keep_their_state_in_registers() {
    for (k, text) in OPTIX_FILES.iter().enumerate() {
        let start = text.split_once(".entry __raygen__").map_or("", |t| t.1);
        let head = start.split_once(".reg").map_or("", |t| t.0);
        let bytes: u32 = head.split_once("__local_depot").and_then(|t| t.1.split(['[', ']']).nth(1)).map_or(0, |n| n.parse().unwrap());
        // the drawn look keeps its lamps in a table
        assert!(bytes <= if kernel_name(k) == "toon" { 720 } else { 256 }, "{}: {bytes} bytes", kernel_name(k));
    }
}

/// The best and the middle of 20 tries, and the first one after the denoiser did something else.
#[test]
#[ignore = "measures; run with --release"]
fn denoising_speed() {
    let mut d = match optix::Optix::new() { Ok(d) => d, Err(e) => return println!("skipped: {e}") };
    for (w, h) in [(960, 540), (1920, 1080), (3840, 2160)] {
        for flow in [None, Some(0.0)] {
            let p = painting(w, h, 0.0, 1);
            denoised(&mut d, &p, w, flow, 0.0, false);
            let job = DenoiseJob { width: w, height: h, color: 1, albedo: 2, normal: 3, flow: flow.map(|_| 5), temporal: flow.is_some(), output: 4, blend: 0.0, double: false };
            let mut run = |job: &DenoiseJob| { let s = std::time::Instant::now(); d.denoise(job).unwrap(); s.elapsed().as_secs_f32() * 1e3 };
            let mut t: Vec<f32> = (0..20).map(|_| run(&job)).collect();
            t.sort_by(f32::total_cmp);
            run(&DenoiseJob { width: 64, height: 64, flow: None, temporal: false, ..job });
            println!("{w}x{h}{}: {:.1} ms, {:.1} ms, first {:.1} ms", if flow.is_some() { " in a film" } else { "" }, t[0], t[10], run(&job));
        }
    }
}

/// What small things cost: opening a device, memory, thousands of small meshes.
#[test]
#[ignore = "measures; run with --release"]
fn small_costs() {
    let now = std::time::Instant::now;
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f32() * 1e3;
    for want in [Device::Cpu, Device::Cuda, Device::Optix] {
        let t = now();
        let mut d = match open(want) { Ok(d) => d, Err(e) => { println!("skipped: {e}"); continue } };
        println!("{want:?}: first opened in {:.0} ms", ms(t));
        let t = now();
        drop(open(want).unwrap());
        println!("  second one {:.2} ms", ms(t));
        let small = vec![0u8; 5000];
        let t = now();
        (0..2000).for_each(|k| _ = d.upload(k, &small).unwrap());
        println!("  upload of 5 kB: {:.3} ms", ms(t) / 2000.0);
        let t = now();
        (0..2000).for_each(|k| _ = d.upload(k, &small).unwrap());
        println!("  again: {:.3} ms", ms(t) / 2000.0);
        let t = now();
        (0..2000).for_each(|k| _ = d.free(k));
        println!("  free: {:.3} ms", ms(t) / 2000.0);
        let s = primitive("torus");
        let t = now();
        (0..2000).for_each(|k| d.mesh(k, &s.positions, &s.indices, false).unwrap());
        println!("  2000 meshes of {} triangles: {:.0} ms", s.indices.len(), ms(t));
        let t = now();
        (0..2000).for_each(|k| d.mesh(k, &s.positions, &s.indices, true).unwrap());
        println!("  moved: {:.0} ms", ms(t));
        let t = now();
        (0..2000).for_each(|k| d.mesh(k, &s.positions, &s.indices, true).unwrap());
        println!("  moved again: {:.0} ms", ms(t));
        let list: Vec<_> = (0..2000).map(|k| Instance { mesh: k, object_to_world: Affine3A::from_translation(vec3(k as f32, 0.0, 0.0)), mask: 1 }).collect();
        let t = now();
        let a = d.scene(&list).unwrap();
        println!("  placed: {:.2} ms", ms(t));
        let (t, cpu) = (now(), cpu_time());
        let least = (0..1000).map(|_| d.rays(&a, &[DOWN], false).unwrap().1).fold(f32::INFINITY, f32::min);
        println!("  a launch with one ray: {least:.3} ms, with copying {:.3} ms, {:.3} ms of processor time", ms(t) / 1000.0, (cpu_time() - cpu) / 1000.0);
        let (t, cpu) = (now(), cpu_time());
        (0..20).for_each(|_| _ = d.rays(&a, &vec![DOWN; 4 << 20], false).unwrap());
        println!("  4 million rays: {:.1} ms, {:.1} ms of processor time", ms(t) / 20.0, (cpu_time() - cpu) / 20.0);
        let big = vec![1u8; 256 << 20];
        let t = now();
        d.upload(0, &big).unwrap();
        println!("  upload: {:.1} GB/s", 0.268435 / ms(t) * 1e3);
        let t = now();
        let mut back = vec![0u8; 32 << 20];
        d.download(0, &mut back).unwrap();
        println!("  download: {:.1} GB/s", 0.0335 / ms(t) * 1e3);
    }
}

/// What the first picture waits for: starting the device, then each kernel. With `OPTIX_CACHE_PATH` and
/// `CUDA_CACHE_PATH` on new folders it shows the very first start, when the driver compiles.
#[test]
#[ignore = "measures; run with --release, alone"]
fn start_up() {
    struct Print;
    impl log::Log for Print {
        fn enabled(&self, _: &log::Metadata) -> bool { true }
        fn log(&self, r: &log::Record) { println!("    {}", r.args()) }
        fn flush(&self) {}
    }
    _ = log::set_logger(&Print);
    log::set_max_level(log::LevelFilter::Debug);
    for want in [Device::Optix, Device::Cuda] {
        let t = std::time::Instant::now();
        let Ok(mut d) = open(want) else { continue };
        println!("{want:?}: started in {:.0} ms", t.elapsed().as_secs_f32() * 1e3);
        (0..KERNELS.len()).for_each(|k| d.prepare(k).unwrap());
    }
}
