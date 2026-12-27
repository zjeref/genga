use super::Soup;
use image::RgbaImage;
use genga_core::*;
use rayon::prelude::*;

/// A head seen from the front, without perspective: colour and depth of every place.
pub struct View {
    pub w: usize,
    pub h: usize,
    /// x and z of the left upper corner
    pub at: Vec2,
    /// metres per pixel
    pub px: f32,
    /// L 0..100, a (green to red), b (blue to yellow)
    pub lab: Vec<Vec3>,
    pub rgb: Vec<[u8; 3]>,
    /// y of the surface, infinite where there is none
    pub y: Vec<f32>,
}

pub fn lab(c: [u8; 3]) -> Vec3 {
    let l = Vec3::from(c.map(|v| { let v = v as f32 / 255.0; if v > 0.04045 { ((v + 0.055) / 1.055).powf(2.4) } else { v / 12.92 } }));
    let f = |r: Vec3, white: f32| { let v = r.dot(l) / white; if v > 0.008856 { v.cbrt() } else { 7.787 * v + 16.0 / 116.0 } };
    let (x, y, z) = (f(vec3(0.4124, 0.3576, 0.1805), 0.9505), f(vec3(0.2126, 0.7152, 0.0722), 1.0), f(vec3(0.0193, 0.1192, 0.9505), 1.089));
    vec3(116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z))
}

/// Colour of a picture at a UV place, the nearest pixel.
pub fn texel(pic: &RgbaImage, uv: Vec2) -> [u8; 3] {
    let f = |v: f32, n: u32| ((v.rem_euclid(1.0) * n as f32) as u32).min(n - 1);
    let p = pic.get_pixel(f(uv.x, pic.width()), f(1.0 - uv.y, pic.height()));
    [p[0], p[1], p[2]]
}

impl View {
    /// Everything of the model above the height `from`, `wide` pixels from ear to ear.
    pub fn new(s: &Soup, pic: &RgbaImage, from: f32, wide: usize) -> View {
        let faces: Vec<_> = s.f.iter().filter(|f| f.v.iter().all(|v| s.p[*v as usize].z >= from)).collect();
        let b = Aabb::from_points(faces.iter().flat_map(|f| f.v.iter().map(|v| &s.p[*v as usize])));
        let px = (b.max.x - b.min.x).max(1e-6) / wide as f32;
        let (w, h) = (wide + 1, (((b.max.z - b.min.z) / px) as usize + 1).min(wide * 4));
        View { w, h, at: vec2(b.min.x, b.max.z), px, lab: vec![], rgb: vec![], y: vec![] }.see(s, pic)
    }
    /// The same place seen again, with `k` times as many pixels per side.
    pub fn like(v: &View, s: &Soup, pic: &RgbaImage, k: usize) -> View {
        View { w: (v.w - 1) * k + 1, h: (v.h - 1) * k + 1, at: v.at, px: v.px / k as f32, lab: vec![], rgb: vec![], y: vec![] }.see(s, pic)
    }
    fn see(mut self, s: &Soup, pic: &RgbaImage) -> View {
        let (w, h) = (self.w, self.h);
        (self.rgb, self.y) = (vec![[0; 3]; w * h], vec![f32::INFINITY; w * h]);
        let mut o = self;
        let low = o.at.y - h as f32 * o.px;
        for f in s.f.iter().filter(|f| f.v.iter().any(|v| s.p[*v as usize].z >= low)) {
            let p = f.v.map(|v| s.p[v as usize]);
            if (p[1] - p[0]).cross(p[2] - p[0]).y >= 0.0 {
                continue;
            }
            let q = p.map(|p| o.pixel(vec2(p.x, p.z)));
            let area = (q[1] - q[0]).perp_dot(q[2] - q[0]);
            if area.abs() < 1e-9 {
                continue;
            }
            let (lo, hi) = (q[0].min(q[1]).min(q[2]), q[0].max(q[1]).max(q[2]));
            for y in lo.y.floor().max(0.0) as usize..=(hi.y.ceil() as usize).min(h - 1) {
                for x in lo.x.floor().max(0.0) as usize..=(hi.x.ceil() as usize).min(w - 1) {
                    let c = vec2(x as f32, y as f32);
                    let k = [(q[1] - c).perp_dot(q[2] - c), (q[2] - c).perp_dot(q[0] - c), (q[0] - c).perp_dot(q[1] - c)].map(|v| v / area);
                    if k.iter().any(|v| *v < -1e-4) {
                        continue;
                    }
                    let y3 = k[0] * p[0].y + k[1] * p[1].y + k[2] * p[2].y;
                    let i = y * w + x;
                    if y3 < o.y[i] {
                        o.y[i] = y3;
                        o.rgb[i] = texel(pic, f.uv[0] * k[0] + f.uv[1] * k[1] + f.uv[2] * k[2]);
                    }
                }
            }
        }
        o.lab = o.rgb.par_iter().map(|c| lab(*c)).collect();
        o
    }
    /// Pixel of a place (x, z).
    pub fn pixel(&self, p: Vec2) -> Vec2 {
        vec2(p.x - self.at.x, self.at.y - p.y) / self.px
    }
    pub fn place(&self, x: f32, y: f32) -> Vec2 {
        vec2(self.at.x + x * self.px, self.at.y - y * self.px)
    }
    pub fn index(&self, p: Vec2) -> Option<usize> {
        let q = self.pixel(p).round();
        (q.x >= 0.0 && q.y >= 0.0 && (q.x as usize) < self.w && (q.y as usize) < self.h).then(|| q.y as usize * self.w + q.x as usize)
    }
    /// How far to the front (y) the surface is at a place, between the pixels.
    pub fn depth(&self, p: Vec2) -> Option<f32> {
        let q = self.pixel(p);
        let (x, y) = (q.x.floor(), q.y.floor());
        if x < 0.0 || y < 0.0 || x as usize + 1 >= self.w || y as usize + 1 >= self.h {
            return None;
        }
        let i = y as usize * self.w + x as usize;
        let c = [self.y[i], self.y[i + 1], self.y[i + self.w], self.y[i + self.w + 1]];
        if c.iter().any(|v| v.is_infinite()) {
            return c.iter().copied().find(|v| v.is_finite());
        }
        let (u, v) = (q.x - x, q.y - y);
        Some(lerp(lerp(c[0], c[1], u), lerp(c[2], c[3], u), v))
    }
}
