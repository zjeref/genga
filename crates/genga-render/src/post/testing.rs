//! Frames for tests: a small rasterizer that fills every buffer of a [`Frame`], and a contact sheet.

use crate::{Frame, View};
use image::{Rgba, RgbaImage};
use genga_core::*;
use rayon::prelude::*;
use std::sync::Arc;

pub struct Item {
    pub mesh: Arc<RenderMesh>,
    pub at: Affine3A,
    pub instance: u32,
    pub material: u32,
    pub color: [f32; 3],
    /// linear RGB, width factor
    pub line: [f32; 4],
}

pub fn shape(name: &str) -> Arc<RenderMesh> {
    let mut m = Primitive::from_name(name).unwrap().build();
    if matches!(name, "monkey" | "uv_sphere" | "capsule" | "torus") {
        m.set_smooth(true);
    }
    RenderMesh::from_mesh(&m).shared()
}
pub fn capsule(from: Vec3, to: Vec3, radius: f32) -> Arc<RenderMesh> {
    let len = (to - from).length();
    let mut m = Primitive::Capsule { segments: 48, rings: 12, radius, depth: len + 2.0 * radius }.build();
    m.set_smooth(true);
    let q = Quat::from_rotation_arc(Vec3::Z, (to - from).normalize());
    let p: Vec<Vec3> = m.positions.iter().map(|p| q * *p + (from + to) * 0.5).collect();
    m.positions = p.into();
    m.touch();
    RenderMesh::from_mesh(&m).shared()
}

pub fn camera(eye: Vec3, target: Vec3, lens: f32) -> EvalCamera {
    let t = Affine3A::from_rotation_translation(look_rotation(target - eye), eye);
    EvalCamera { object: "Camera".into(), camera: Arc::new(Camera { lens, ..Default::default() }), transform: t, prev_transform: t, focus_distance: 5.0 }
}

const NOBODY: u32 = u32::MAX;
#[derive(Clone, Copy)]
struct Hit {
    depth: f32,
    item: u32,
    material: u32,
    normal: Vec3,
}

fn raster(items: &[Item], cam: &EvalCamera, w: usize, h: usize) -> Vec<Hit> {
    let mut out = vec![Hit { depth: f32::INFINITY, item: NOBODY, material: 0, normal: Vec3::ZERO }; w * h];
    let (view, proj) = (cam.view(), cam.projection(w as u32, h as u32));
    // screen triangles: x, y in pixels, 1/depth (or depth for an orthographic camera)
    let ortho = cam.camera.kind == CameraKind::Ortho;
    let mut tris = vec![];
    for (k, it) in items.iter().enumerate() {
        let nm = Mat3A::from(it.at.matrix3).inverse().transpose();
        let v: Vec<(Vec3, Vec3, f32)> = it.mesh.positions.iter().zip(it.mesh.normals.iter()).map(|(p, n)| {
            let q = view.transform_point3(it.at.transform_point3(*p));
            let c = proj * q.extend(1.0);
            let s = vec3((c.x / c.w * 0.5 + 0.5) * w as f32, (0.5 - c.y / c.w * 0.5) * h as f32, if ortho { -q.z } else { -1.0 / q.z });
            (s, Vec3::from(nm * Vec3A::from(*n)).normalize_or(Vec3::Z), -q.z)
        }).collect();
        for (t, i) in it.mesh.indices.iter().enumerate() {
            let q = i.map(|i| v[i as usize]);
            if q.iter().all(|q| q.2 > 0.01) {
                tris.push((q, k as u32, it.material + it.mesh.tri_material[t]));
            }
        }
    }
    let band = h.div_ceil(40).max(1);
    out.par_chunks_mut(w * band).enumerate().for_each(|(b, rows)| {
        let (top, bottom) = (b * band, b * band + rows.len() / w);
        for (q, item, material) in &tris {
            let [a, b, c] = q.map(|p| p.0);
            let area = (b - a).truncate().perp_dot((c - a).truncate());
            let y0 = (a.y.min(b.y).min(c.y) - 0.5).ceil().max(top as f32) as usize;
            let y1 = ((a.y.max(b.y).max(c.y) - 0.5).floor() + 1.0).clamp(0.0, bottom as f32) as usize;
            if area == 0.0 || y0 >= y1 {
                continue;
            }
            let x0 = (a.x.min(b.x).min(c.x) - 0.5).ceil().max(0.0) as usize;
            let x1 = ((a.x.max(b.x).max(c.x) - 0.5).floor() + 1.0).clamp(0.0, w as f32) as usize;
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = vec2(x as f32 + 0.5, y as f32 + 0.5);
                    let u = (b.truncate() - p).perp_dot(c.truncate() - p) / area;
                    let v = (c.truncate() - p).perp_dot(a.truncate() - p) / area;
                    let t = 1.0 - u - v;
                    if u < 0.0 || v < 0.0 || t < 0.0 {
                        continue;
                    }
                    let s = a.z * u + b.z * v + c.z * t;
                    let z = if ortho { s } else { 1.0 / s };
                    let o = &mut rows[(y - top) * w + x];
                    if z < o.depth {
                        let k = if ortho { [u, v, t] } else { [u * a.z * z, v * b.z * z, t * c.z * z] };
                        *o = Hit { depth: z, item: *item, material: *material, normal: (q[0].1 * k[0] + q[1].1 * k[1] + q[2].1 * k[2]).normalize_or(Vec3::Z) };
                    }
                }
            }
        }
    });
    out
}

/// Cel-shaded picture with all buffers. `sky` = light behind everything; `None` leaves it transparent.
pub fn shoot(items: &[Item], cam: &EvalCamera, w: u32, h: u32, aux_scale: u32, sky: Option<[f32; 3]>) -> Frame {
    let (wu, hu, s) = (w as usize, h as usize, aux_scale.max(1) as usize);
    let hits = raster(items, cam, wu * s, hu * s);
    let fine;
    let (shown, k) = if s == 1 { fine = raster(items, cam, wu * 2, hu * 2); (&fine, 2) } else { (&hits, s) };
    let sun = vec3(-0.5, -0.6, 0.65).normalize();
    let shade = |t: &Hit, y: f32| match items.get(t.item as usize) {
        Some(i) => Vec3::from(i.color).extend(1.0) * if t.normal.dot(sun) > 0.15 { 1.0 } else { 0.45 },
        None => sky.map_or(Vec4::ZERO, |c| (Vec3::from(c) * (0.6 + 0.8 * y)).extend(1.0)),
    }.truncate().extend(if t.item == NOBODY && sky.is_none() { 0.0 } else { 1.0 });
    let color = (0..wu * hu).into_par_iter().map(|i| {
        let (x, y) = (i % wu, i / wu);
        let c: Vec4 = (0..k * k).map(|j| shade(&shown[(y * k + j / k) * wu * k + x * k + j % k], y as f32 / hu as f32)).sum();
        (c / (k * k) as f32).to_array()
    }).collect();
    let first = |f: &(dyn Fn(&Hit) -> [f32; 3] + Sync)| (0..wu * hu).map(|i| f(&hits[(i / wu * s) * wu * s + i % wu * s])).collect();
    Frame {
        width: w, height: h, aux_scale, color,
        albedo: first(&|t| items.get(t.item as usize).map_or([0.0; 3], |i| i.color)),
        normal: hits.iter().map(|t| t.normal.to_array()).collect(),
        depth: hits.iter().map(|t| t.depth).collect(),
        motion: vec![[0.0; 2]; wu * hu],
        instance_id: hits.iter().map(|t| items.get(t.item as usize).map_or(0, |i| i.instance + 1)).collect(),
        material_id: hits.iter().map(|t| if t.item == NOBODY { 0 } else { (t.material + 1) << 16 }).collect(),
        line: hits.iter().map(|t| items.get(t.item as usize).map_or([0.0, 0.0, 0.0, 1.0], |i| i.line)).collect(),
        pixel_size: View { camera: cam.clone(), width: w, height: h }.pixel_size(),
        ..Default::default()
    }
}

/// A girl-like figure (one instance for body and limbs, others for clothes and hair), a monkey, boxes,
/// a ball and a floor. `t` moves her arm and turns the monkey.
pub fn cast(t: f32) -> Vec<Item> {
    const SKIN: [f32; 3] = [0.92, 0.62, 0.46];
    let ink = [0.03, 0.015, 0.03, 1.0];
    let at = |p: Vec3, s: Vec3| Affine3A::from_scale_rotation_translation(s, Quat::IDENTITY, p);
    let mut v = vec![];
    let mut add = |mesh: Arc<RenderMesh>, at: Affine3A, instance: u32, material: u32, color: [f32; 3]| v.push(Item { mesh, at, instance, material, color, line: ink });
    let (ball, i) = (shape("uv_sphere"), Affine3A::IDENTITY);
    let floor = Arc::new(RenderMesh::from_mesh(&Primitive::Grid { x_subdivisions: 80, y_subdivisions: 80, size: 80.0 }.build()));
    add(floor, i, 0, 0, [0.42, 0.5, 0.36]);
    let limb = |a: Vec3, b: Vec3, r: f32| capsule(a, b, r);
    // body: skin parts share instance and material, so only depth and folds separate them
    let hand = vec3(0.12 + 0.12 * t.sin(), -0.32, 1.02 + 0.1 * t.cos());
    let elbow = vec3(0.36, -0.12, 0.98);
    add(limb(vec3(0.0, 0.0, 0.85), vec3(0.0, 0.0, 1.22), 0.15), i, 1, 10, SKIN);
    add(limb(vec3(0.19, 0.0, 1.27), elbow, 0.05), i, 1, 10, SKIN);
    add(limb(elbow, hand, 0.045), i, 1, 10, SKIN);
    add(limb(vec3(-0.19, 0.0, 1.27), vec3(-0.3, 0.02, 0.98), 0.05), i, 1, 10, SKIN);
    add(limb(vec3(-0.3, 0.02, 0.98), vec3(-0.33, -0.05, 0.72), 0.045), i, 1, 10, SKIN);
    for s in [-1.0, 1.0] {
        add(limb(vec3(0.085 * s, 0.0, 0.8), vec3(0.09 * s, 0.0, 0.42), 0.07), i, 1, 10, SKIN);
        add(limb(vec3(0.09 * s, 0.0, 0.42), vec3(0.09 * s, 0.03, 0.06), 0.055), i, 1, 10, SKIN);
        add(ball.clone(), at(vec3(0.09 * s, -0.04, 0.05), vec3(0.06, 0.12, 0.05)), 2, 20, [0.25, 0.09, 0.05]);
        // eyes
        add(ball.clone(), at(vec3(0.068 * s, -0.158, 1.555), vec3(0.034, 0.03, 0.05)), 3, 31, [0.05, 0.22, 0.6]);
    }
    add(limb(vec3(0.0, 0.0, 1.3), vec3(0.0, 0.0, 1.45), 0.05), i, 1, 10, SKIN);
    add(ball.clone(), at(vec3(0.0, 0.0, 1.57), vec3(0.165, 0.175, 0.185)), 1, 10, SKIN);
    let skirt = Arc::new(RenderMesh::from_mesh(&{
        let mut m = Primitive::Cone { vertices: 64, radius1: 0.34, radius2: 0.15, depth: 0.36 }.build();
        m.set_smooth_by_angle(0.7);
        m
    }));
    add(skirt, at(vec3(0.0, 0.0, 0.82), Vec3::ONE), 4, 40, [0.12, 0.2, 0.5]);
    // hair: a cap and pointed locks, one instance, one material
    add(ball.clone(), at(vec3(0.0, 0.035, 1.61), vec3(0.19, 0.185, 0.19)), 5, 50, [0.75, 0.28, 0.12]);
    let lock = Arc::new(RenderMesh::from_mesh(&{
        let mut m = Primitive::Cone { vertices: 24, radius1: 0.05, radius2: 0.0, depth: 0.26 }.build();
        m.set_smooth_by_angle(1.0);
        m
    }));
    for k in 0..9 {
        let a = (k as f32 - 4.0) * 0.34;
        let p = vec3(a.sin() * 0.172, -a.cos() * 0.172, 1.615);
        let q = Quat::from_rotation_z(a) * Quat::from_rotation_x(PI_F + 0.12);
        add(lock.clone(), Affine3A::from_scale_rotation_translation(vec3(1.0, 0.45, 1.0), q, p), 5, 50, [0.75, 0.28, 0.12]);
    }
    add(shape("monkey"), Affine3A::from_scale_rotation_translation(Vec3::splat(0.42), Quat::from_rotation_z(0.5 + 0.3 * t), vec3(-1.1, 0.25, 0.42)), 6, 60, [0.55, 0.36, 0.2]);
    add(shape("cube"), Affine3A::from_scale_rotation_translation(Vec3::splat(0.25), Quat::from_rotation_z(0.6), vec3(0.95, 0.1, 0.25)), 7, 70, [0.7, 0.7, 0.72]);
    add(shape("cube"), Affine3A::from_scale_rotation_translation(Vec3::splat(0.14), Quat::from_rotation_z(0.2), vec3(0.93, 0.08, 0.64)), 7, 71, [0.8, 0.45, 0.15]);
    add(shape("torus"), Affine3A::from_scale_rotation_translation(Vec3::splat(0.22), Quat::from_rotation_x(1.1), vec3(1.55, 0.6, 0.3)), 8, 80, [0.8, 0.2, 0.3]);
    add(ball, at(vec3(1.9, 6.0, 0.5), Vec3::splat(0.5)), 9, 90, [0.85, 0.8, 0.3]);
    v
}
const PI_F: f32 = std::f32::consts::PI;
pub const SKY: [f32; 3] = [0.35, 0.6, 0.95];
pub fn cast_camera() -> EvalCamera {
    camera(vec3(0.1, -4.6, 1.25), vec3(0.15, 0.0, 0.9), 50.0)
}

/// Pictures side by side, `columns` per row, top left corners aligned.
pub fn sheet(pictures: &[RgbaImage], columns: usize) -> RgbaImage {
    let (w, h) = pictures.iter().fold((1, 1), |m, p| (m.0.max(p.width()), m.1.max(p.height())));
    let rows = pictures.len().div_ceil(columns);
    let mut out = RgbaImage::from_pixel((w + 4) * columns as u32, (h + 4) * rows as u32, Rgba([90, 20, 90, 255]));
    for (i, p) in pictures.iter().enumerate() {
        image::imageops::overlay(&mut out, p, (i % columns) as i64 * (w + 4) as i64, (i / columns) as i64 * (h + 4) as i64);
    }
    out
}
/// Where picture tests write; `None` (no pictures) unless `GENGA_PICTURES` is set.
pub fn save(name: &str, p: &RgbaImage) {
    if let Some(d) = std::env::var_os("GENGA_PICTURES") {
        p.save(std::path::Path::new(&d).join(name)).unwrap();
    }
}

/// Best of `n` runs: wall milliseconds, and processor milliseconds of all threads together (the number to
/// trust while other programs keep the machine busy).
pub fn measure<T>(n: usize, mut prepare: impl FnMut() -> T, mut run: impl FnMut(T)) -> String {
    let cpu = || -> f64 {
        let of = |p: std::path::PathBuf| std::fs::read_to_string(p.join("schedstat")).ok()?.split(' ').next()?.parse::<f64>().ok();
        std::fs::read_dir("/proc/self/task").map_or(0.0, |d| d.flatten().filter_map(|t| of(t.path())).sum::<f64>() / 1e6)
    };
    let (mut wall, mut work) = (f64::INFINITY, f64::INFINITY);
    for _ in 0..n {
        let x = prepare();
        let (c, t) = (cpu(), std::time::Instant::now());
        run(x);
        wall = wall.min(t.elapsed().as_secs_f64() * 1e3);
        work = work.min(cpu() - c);
    }
    format!("{wall:6.1} ms ({work:.0} ms of work)")
}

/// Part of a picture, enlarged without smoothing.
pub fn zoom(p: &RgbaImage, x: u32, y: u32, w: u32, h: u32, times: u32) -> RgbaImage {
    image::imageops::resize(&image::imageops::crop_imm(p, x, y, w, h).to_image(), w * times, h * times, image::imageops::FilterType::Nearest)
}
