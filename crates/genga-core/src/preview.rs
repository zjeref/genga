//! A tiny software renderer for looking at geometry while working on it: no GPU, no scene, no
//! dependencies. Not for final pictures (that is `genga-render`).
//!
//! ```no_run
//! # use genga_core::*;
//! let m = Primitive::from_name("monkey").unwrap().build();
//! preview::sheet(&m, 900).save("monkey.png").unwrap(); // perspective, front, right, top; with edges
//! ```

use crate::*;
use std::io::Write;

/// 8-bit RGB picture, row 0 on top.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<[u8; 3]>,
    depth: Vec<f32>,
}
/// Something to draw.
pub struct Item<'a> {
    pub mesh: &'a Mesh,
    pub transform: Affine3A,
    pub color: [f32; 3],
    /// draw polygon edges on top
    pub edges: bool,
}

impl Picture {
    pub fn new(width: usize, height: usize) -> Picture {
        Picture { width, height, rgb: vec![[38, 40, 46]; width * height], depth: vec![f32::INFINITY; width * height] }
    }
    pub fn save(&self, path: impl AsRef<std::path::Path>) -> Result<()> {
        let path = path.as_ref();
        std::fs::write(path, self.png()).map_err(|e| Error::io(path, e))
    }
    pub fn png(&self) -> Vec<u8> {
        let mut raw = Vec::with_capacity((self.width * 3 + 1) * self.height);
        for row in self.rgb.chunks(self.width.max(1)) {
            raw.push(0);
            raw.extend(row.iter().flatten());
        }
        let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
        z.write_all(&raw).unwrap();
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8], data: &[u8]| {
            out.extend((data.len() as u32).to_be_bytes());
            let mut c = flate2::Crc::new();
            c.update(kind);
            c.update(data);
            out.extend(kind);
            out.extend(data);
            out.extend(c.sum().to_be_bytes());
        };
        let mut head = [(self.width as u32).to_be_bytes(), (self.height as u32).to_be_bytes()].concat();
        head.extend([8, 2, 0, 0, 0]);
        chunk(b"IHDR", &head);
        chunk(b"IDAT", &z.finish().unwrap());
        chunk(b"IEND", &[]);
        out
    }

    /// Draw items as seen by `view_proj` (world -> clip, depth 0..1) into the rectangle x, y, w, h.
    pub fn draw(&mut self, items: &[Item], view_proj: &Mat4, eye_dir: Vec3, rect: [usize; 4]) {
        let [rx, ry, rw, rh] = rect;
        for it in items {
            let rm = RenderMesh::from_mesh(it.mesh);
            let to_px = |p: Vec3| {
                let c = *view_proj * it.transform.transform_point3(p).extend(1.0);
                (vec3(rx as f32 + (c.x / c.w * 0.5 + 0.5) * rw as f32, ry as f32 + (0.5 - c.y / c.w * 0.5) * rh as f32, c.z / c.w), c.w > 1e-6)
            };
            let pts: Vec<_> = rm.positions.iter().map(|p| to_px(*p)).collect();
            let nm = Mat3A::from(it.transform.matrix3).inverse().transpose();
            let nrm: Vec<Vec3> = rm.normals.iter().map(|n| Vec3::from(nm * Vec3A::from(*n)).normalize_or(Vec3::Z)).collect();
            for (k, t) in rm.indices.iter().enumerate() {
                let q = t.map(|i| pts[i as usize]);
                if q.iter().any(|p| !p.1) {
                    continue;
                }
                let [a, b, c] = q.map(|p| p.0);
                let area = (b - a).truncate().perp_dot((c - a).truncate());
                if area == 0.0 {
                    continue;
                }
                let slot = rm.tri_material[k];
                let base = if slot == 0 && !rm.colors.is_empty() { let c = t.map(|i| rm.colors[i as usize]); std::array::from_fn(|k| (c[0][k] + c[1][k] + c[2][k]) / 3.0 * it.color[k]) } else if slot == 0 { it.color } else { color::hsv_to_rgb([slot as f32 * 0.381 % 1.0, 0.55, 0.8]) };
                let (x0, x1) = (a.x.min(b.x).min(c.x).floor().max(rx as f32) as usize, a.x.max(b.x).max(c.x).ceil().min((rx + rw) as f32) as usize);
                let (y0, y1) = (a.y.min(b.y).min(c.y).floor().max(ry as f32) as usize, a.y.max(b.y).max(c.y).ceil().min((ry + rh) as f32) as usize);
                for y in y0..y1 {
                    for x in x0..x1 {
                        let p = vec2(x as f32 + 0.5, y as f32 + 0.5);
                        let u = (b.truncate() - p).perp_dot(c.truncate() - p) / area;
                        let v = (c.truncate() - p).perp_dot(a.truncate() - p) / area;
                        let w = 1.0 - u - v;
                        if u < 0.0 || v < 0.0 || w < 0.0 {
                            continue;
                        }
                        let z = a.z * u + b.z * v + c.z * w;
                        let i = y * self.width + x;
                        if z >= self.depth[i] {
                            continue;
                        }
                        self.depth[i] = z;
                        let n = (nrm[t[0] as usize] * u + nrm[t[1] as usize] * v + nrm[t[2] as usize] * w).normalize_or(Vec3::Z);
                        let facing = -n.dot(eye_dir);
                        // back sides are drawn red, so flipped normals are obvious
                        let base = if facing < -0.05 { [0.75, 0.08, 0.06] } else { base };
                        let light = 0.25 + 0.6 * n.dot(vec3(-0.35, -0.5, 0.8).normalize()).max(0.0) + 0.25 * facing.abs();
                        self.rgb[i] = color::linear_to_srgb8(base.map(|c| c * light));
                    }
                }
            }
            if it.edges {
                for e in &it.mesh.edges {
                    let ((a, oa), (b, ob)) = (to_px(it.mesh.positions[e[0] as usize]), to_px(it.mesh.positions[e[1] as usize]));
                    if !oa || !ob {
                        continue;
                    }
                    let n = (b - a).truncate().abs().max_element().ceil().clamp(1.0, 8000.0);
                    for s in 0..=n as usize {
                        let p = a.lerp(b, s as f32 / n);
                        let (x, y) = (p.x as isize, p.y as isize);
                        if x < rx as isize || y < ry as isize || x >= (rx + rw) as isize || y >= (ry + rh) as isize {
                            continue;
                        }
                        let i = y as usize * self.width + x as usize;
                        if p.z <= self.depth[i] + 2e-3 {
                            self.rgb[i] = self.rgb[i].map(|c| (c as f32 * 0.45) as u8);
                        }
                    }
                }
            }
        }
    }
}

/// One view of several items from direction `dir` (where the camera looks), framed to fit.
pub fn view(items: &[Item], dir: Vec3, width: usize, height: usize) -> Picture {
    let mut p = Picture::new(width, height);
    into(&mut p, items, dir, [0, 0, width, height]);
    p
}
/// Perspective, front, right and top views of one mesh, with edges.
pub fn sheet(m: &Mesh, size: usize) -> Picture {
    let item = [Item { mesh: m, transform: Affine3A::IDENTITY, color: [0.55, 0.56, 0.6], edges: true }];
    let mut p = Picture::new(size, size);
    let h = size / 2;
    into(&mut p, &item, vec3(-0.6, 1.0, -0.55), [0, 0, h, h]);
    into(&mut p, &item, Vec3::Y, [h, 0, h, h]);
    into(&mut p, &item, Vec3::NEG_X, [0, h, h, h]);
    into(&mut p, &item, Vec3::NEG_Z, [h, h, h, h]);
    p
}
fn into(p: &mut Picture, items: &[Item], dir: Vec3, rect: [usize; 4]) {
    let b = items.iter().fold(Aabb::EMPTY, |b, i| b.union(&i.mesh.bounds().transformed(&i.transform)));
    if b.is_empty() {
        return;
    }
    let d = dir.normalize();
    let (r, size) = (b.radius().max(1e-4) * 1.08, vec2(rect[2] as f32, rect[3] as f32));
    let cam = EvalCamera {
        object: "".into(),
        camera: std::sync::Arc::new(Camera { kind: CameraKind::Ortho, ortho_scale: 2.0 * r * size.max_element() / size.min_element(), clip_start: 0.0, clip_end: 4.0 * r, ..Default::default() }),
        transform: Affine3A::from_rotation_translation(look_rotation(d), b.center() - d * 2.0 * r),
        prev_transform: Affine3A::IDENTITY,
        focus_distance: 1.0,
    };
    let vp = cam.projection(rect[2] as u32, rect[3] as u32) * cam.view();
    p.draw(items, &vp, d, rect);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draws_something_in_the_middle() {
        let m = Primitive::from_name("sphere").unwrap().build();
        let p = view(&[Item { mesh: &m, transform: Affine3A::IDENTITY, color: [0.8; 3], edges: false }], Vec3::Y, 64, 64);
        assert!(p.rgb[32 * 64 + 32][0] > 120 && p.rgb[0] == [38, 40, 46]);
        assert_eq!(&p.png()[1..4], b"PNG");
    }
}
