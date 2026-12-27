//! Drawing a scene from chosen cameras without a renderer: textured, softly lit, with depth. What the
//! networks look at when a mesh gets its skeleton.

use image::{Rgb, RgbImage};
use genga_core::*;
use genga_io::paint::{Paint, paint};
use rayon::prelude::*;
use std::sync::Arc;

/// Triangles in world space with their colours.
#[derive(Default)]
pub struct Body {
    pub parts: Vec<Part>,
    pub bounds: Aabb,
}
pub struct Part {
    pub object: Arc<str>,
    pub at: Vec<Vec3>,
    pub normal: Vec<Vec3>,
    pub uv: Vec<Vec2>,
    pub color: Vec<Vec3>,
    pub tris: Vec<[u32; 3]>,
    pub slot: Vec<u32>,
    pub paint: Vec<Arc<Paint>>,
}
impl Body {
    /// The instances of `objects` in an evaluated scene; `None` = all.
    pub fn of(doc: &Doc, e: &EvalScene, objects: Option<&[String]>) -> Body {
        let mut paints: IndexMap<Option<String>, Arc<Paint>> = IndexMap::new();
        let mut b = Body { parts: vec![], bounds: Aabb::EMPTY };
        for i in e.instances.iter().filter(|i| objects.is_none_or(|o| o.iter().any(|o| **o == *i.object)) && i.display_type == DisplayType::Textured) {
            let m = &i.mesh;
            let slots = m.tri_material.iter().max().map_or(1, |m| *m as usize + 1);
            let list = (0..slots).map(|s| paints.entry(i.materials.get(s).cloned().flatten()).or_insert_with_key(|n| Arc::new(n.as_ref().map_or_else(Paint::default, |n| paint(doc, n, 1024)))).clone()).collect();
            let turn = Mat3::from(i.transform.matrix3).inverse().transpose();
            let at: Vec<Vec3> = m.positions.par_iter().map(|p| i.transform.transform_point3(*p)).collect();
            b.bounds = b.bounds.union(&Aabb::from_points(&at));
            b.parts.push(Part {
                object: i.object.clone(),
                normal: m.normals.par_iter().map(|n| (turn * *n).normalize_or(Vec3::Z)).collect(),
                at,
                uv: m.uvs.to_vec(),
                color: m.colors.iter().map(|c| Vec3::from_slice(&c[..3])).collect(),
                tris: m.indices.to_vec(),
                slot: m.tri_material.to_vec(),
                paint: list,
            });
        }
        b
    }
    pub fn tri_count(&self) -> usize {
        self.parts.iter().map(|p| p.tris.len()).sum()
    }
}

/// A camera with a picture size. Pixels are measured from the top left, y down.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    /// world -> camera; looks along -Z, +Y is up
    pub view: Affine3A,
    /// pixels per metre at distance 1, or per metre when `flat`
    pub focal: f32,
    /// parallel projection
    pub flat: bool,
    pub size: UVec2,
}
impl Eye {
    /// Look at `target` from the direction `from` so that a ball of `radius` fits.
    pub fn around(target: Vec3, from: Vec3, radius: f32, size: UVec2, fov: f32) -> Eye {
        let from = from.normalize_or(Vec3::NEG_Y);
        let far = radius / (fov / 2.0).sin();
        let at = target + from * far;
        let view = Affine3A::from_rotation_translation(look_rotation(-from), at).inverse();
        Eye { view, focal: size.min_element() as f32 / 2.0 / (fov / 2.0).tan(), flat: false, size }
    }
    /// x and y in pixels, z = metres in front of the camera.
    pub fn see(&self, p: Vec3) -> Vec3 {
        let v = self.view.transform_point3(p);
        let k = if self.flat { self.focal } else { self.focal / (-v.z).max(1e-6) };
        vec3(self.size.x as f32 / 2.0 + v.x * k, self.size.y as f32 / 2.0 - v.y * k, -v.z)
    }
    /// The line of sight through a pixel: start and direction.
    pub fn ray(&self, p: Vec2) -> (Vec3, Vec3) {
        let q = (p - self.size.as_vec2() / 2.0) / self.focal;
        let back = self.view.inverse();
        if self.flat {
            (back.transform_point3(vec3(q.x, -q.y, 0.0)), back.transform_vector3(Vec3::NEG_Z).normalize())
        } else {
            (back.translation.into(), back.transform_vector3(vec3(q.x, -q.y, -1.0)).normalize())
        }
    }
    pub fn position(&self) -> Vec3 {
        self.view.inverse().translation.into()
    }
    /// World direction the camera looks in.
    pub fn forward(&self) -> Vec3 {
        self.view.inverse().transform_vector3(Vec3::NEG_Z).normalize()
    }
}

/// A drawing and how far away everything in it is.
pub struct View {
    pub picture: RgbImage,
    /// metres in front of the camera; infinite where nothing is
    pub depth: Vec<f32>,
    pub eye: Eye,
}
impl View {
    /// The part of the picture where something is.
    pub fn filled(&self) -> Option<crate::Rect> {
        let w = self.eye.size.x as usize;
        let on = |i: usize| self.depth[i].is_finite();
        let ys = 0..self.eye.size.y as usize;
        let top = ys.clone().find(|y| (0..w).any(|x| on(y * w + x)))?;
        let bottom = ys.clone().rev().find(|y| (0..w).any(|x| on(y * w + x)))?;
        let left = (0..w).find(|x| ys.clone().any(|y| on(y * w + x)))?;
        let right = (0..w).rev().find(|x| ys.clone().any(|y| on(y * w + x)))?;
        Some(crate::Rect { min: vec2(left as f32, top as f32), max: vec2(right as f32 + 1.0, bottom as f32 + 1.0) })
    }
    /// Distance at a pixel.
    pub fn depth_at(&self, p: Vec2) -> f32 {
        let (x, y) = (p.x.floor(), p.y.floor());
        if x < 0.0 || y < 0.0 || x >= self.eye.size.x as f32 || y >= self.eye.size.y as f32 { f32::INFINITY } else { self.depth[y as usize * self.eye.size.x as usize + x as usize] }
    }
}

/// Draw the body. Four samples per pixel; thin and see-through parts are cut out, not blended.
pub fn draw(b: &Body, eye: &Eye, background: [u8; 3]) -> View {
    const S: usize = 2;
    let (w, h) = (eye.size.x as usize * S, eye.size.y as usize * S);
    let ground = Vec3::from(background.map(|c| color::srgb_to_linear(c as f32 / 255.0)));
    let seen: Vec<Vec<Vec3>> = b.parts.iter().map(|p| p.at.par_iter().map(|p| eye.see(*p) * vec3(S as f32, S as f32, 1.0)).collect()).collect();
    let (forward, back) = (eye.forward(), eye.view.inverse());
    // light from above and beside the camera, so that a face has a shape from every side
    let lamp = back.transform_vector3(vec3(-0.45, 0.6, 0.66)).normalize();
    const ROWS: usize = 32;
    let bands = h.div_ceil(ROWS);
    // triangles by the band of rows they touch
    let mut bins: Vec<Vec<(u32, u32)>> = vec![vec![]; bands];
    for (k, (p, s)) in b.parts.iter().zip(&seen).enumerate() {
        for (t, tri) in p.tris.iter().enumerate() {
            let q = tri.map(|i| s[i as usize]);
            if q.iter().any(|q| q.z <= 1e-4 || !q.is_finite()) {
                continue;
            }
            let (lo, hi) = (q[0].y.min(q[1].y).min(q[2].y), q[0].y.max(q[1].y).max(q[2].y));
            if hi < 0.0 || lo >= h as f32 {
                continue;
            }
            for band in (lo.max(0.0) as usize / ROWS)..=((hi as usize).min(h - 1) / ROWS) {
                bins[band].push((k as u32, t as u32));
            }
        }
    }
    let mut colors = vec![ground; w * h];
    let mut depth = vec![f32::INFINITY; w * h];
    colors.par_chunks_mut(w * ROWS).zip(depth.par_chunks_mut(w * ROWS)).zip(&bins).enumerate().for_each(|(band, ((colors, depth), list))| {
        let top = band * ROWS;
        let rows = colors.len() / w;
        for &(k, t) in list {
            let (p, s) = (&b.parts[k as usize], &seen[k as usize]);
            let tri = p.tris[t as usize].map(|i| i as usize);
            let [a, b, c] = tri.map(|i| s[i]);
            let area = (b - a).truncate().perp_dot((c - a).truncate());
            if area.abs() < 1e-9 {
                continue;
            }
            let (x0, x1) = (a.x.min(b.x).min(c.x).floor().max(0.0) as usize, (a.x.max(b.x).max(c.x).ceil().max(0.0) as usize).min(w));
            let (y0, y1) = ((a.y.min(b.y).min(c.y).floor().max(0.0) as usize).max(top), (a.y.max(b.y).max(c.y).ceil().max(0.0) as usize).min(top + rows));
            let paint = p.paint.get(p.slot[t as usize] as usize);
            for y in y0..y1 {
                for x in x0..x1 {
                    let q = vec2(x as f32 + 0.5, y as f32 + 0.5);
                    let u = (b.truncate() - q).perp_dot(c.truncate() - q) / area;
                    let v = (c.truncate() - q).perp_dot(a.truncate() - q) / area;
                    let m = 1.0 - u - v;
                    if u < 0.0 || v < 0.0 || m < 0.0 {
                        continue;
                    }
                    // straight lines in space are straight in 1/z
                    let (z, [u, v, m]) = if eye.flat { (a.z * u + b.z * v + c.z * m, [u, v, m]) } else {
                        let z = 1.0 / (u / a.z + v / b.z + m / c.z);
                        (z, [u * z / a.z, v * z / b.z, m * z / c.z])
                    };
                    let i = (y - top) * w + x;
                    if z >= depth[i] {
                        continue;
                    }
                    let mut tone = Vec3::splat(0.8);
                    if let Some(paint) = paint {
                        let mut c = paint.color;
                        if let Some(img) = paint.picture.as_ref().filter(|_| !p.uv.is_empty()) {
                            let uv = p.uv[tri[0]] * u + p.uv[tri[1]] * v + p.uv[tri[2]] * m;
                            c = texel(img, uv);
                        }
                        if c.w < 0.5 {
                            continue;
                        }
                        tone = c.truncate();
                        if paint.vertex_colors && !p.color.is_empty() {
                            tone *= p.color[tri[0]] * u + p.color[tri[1]] * v + p.color[tri[2]] * m;
                        }
                    }
                    depth[i] = z;
                    let n = (p.normal[tri[0]] * u + p.normal[tri[1]] * v + p.normal[tri[2]] * m).normalize_or(Vec3::Z);
                    // both sides are lit: generated meshes have holes and turned faces
                    let n = if n.dot(forward) > 0.0 { -n } else { n };
                    let light = 0.55 + 0.55 * n.dot(lamp).max(0.0);
                    colors[i] = tone.clamp(Vec3::splat(0.01), Vec3::ONE) * light;
                }
            }
        }
    });
    let size = eye.size;
    let mut out = View { picture: RgbImage::new(size.x, size.y), depth: vec![f32::INFINITY; (size.x * size.y) as usize], eye: *eye };
    for y in 0..size.y as usize {
        for x in 0..size.x as usize {
            let (mut c, mut z) = (Vec3::ZERO, f32::INFINITY);
            for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let k = (y * S + j) * w + x * S + i;
                c += colors[k] / (S * S) as f32;
                z = z.min(depth[k]);
            }
            out.picture.put_pixel(x as u32, y as u32, Rgb(color::linear_to_srgb8(c.to_array())));
            out.depth[y * size.x as usize + x] = z;
        }
    }
    out
}

fn texel(img: &image::RgbaImage, uv: Vec2) -> Vec4 {
    let (w, h) = img.dimensions();
    let f = vec2(uv.x.rem_euclid(1.0), 1.0 - uv.y.rem_euclid(1.0));
    let p = img.get_pixel(((f.x * w as f32) as u32).min(w - 1), ((f.y * h as f32) as u32).min(h - 1)).0;
    let l = |c: u8| color::srgb_to_linear(c as f32 / 255.0);
    vec4(l(p[0]), l(p[1]), l(p[2]), p[3] as f32 / 255.0)
}

/// Pictures side by side, all of the same size.
pub fn sheet(pictures: &[RgbImage], columns: usize) -> RgbImage {
    let Some(first) = pictures.first() else { return RgbImage::new(1, 1) };
    let (w, h) = first.dimensions();
    let n = columns.clamp(1, pictures.len().max(1)) as u32;
    let mut out = RgbImage::new(w * n, h * (pictures.len() as u32).div_ceil(n));
    for (i, p) in pictures.iter().enumerate() {
        image::imageops::replace(&mut out, p, (i as u32 % n * w) as i64, (i as u32 / n * h) as i64);
    }
    out
}
