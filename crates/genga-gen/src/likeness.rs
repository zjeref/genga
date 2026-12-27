//! From where was the picture taken, and how well does a model match it?

use genga_core::color;
use image::RgbaImage;
use genga_core::glam::{Vec2, Vec3, vec2, vec3};
use rayon::prelude::*;

/// A model as the comparison sees it: Z up, front to -Y, one colour per triangle (linear).
#[derive(Clone, Debug, Default)]
pub struct Shape {
    pub pos: Vec<Vec3>,
    pub tri: Vec<[u32; 3]>,
    pub color: Vec<Vec3>,
}
impl Shape {
    fn bounds(&self) -> (Vec3, f32) {
        let (lo, hi) = self.pos.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, b), p| (a.min(*p), b.max(*p)));
        ((lo + hi) * 0.5, ((hi - lo).length() * 0.5).max(1e-9))
    }
}
/// The camera of a picture: it looks at the middle of the model. Picture coordinates go from 0 to 1,
/// v downwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    /// radians; 0 = in front (at -Y), a quarter turn = at +X, the left side of the model
    pub azimuth: f32,
    /// radians above the horizon
    pub elevation: f32,
    pub roll: f32,
    /// field of view that the model fills, radians
    pub fov: f32,
    pub center: Vec3,
    pub radius: f32,
    pub scale: f32,
    pub shift: Vec2,
}
impl Eye {
    /// Direction from the model to the camera.
    pub fn direction(&self) -> Vec3 {
        let (sa, ca, se, ce) = (self.azimuth.sin(), self.azimuth.cos(), self.elevation.sin(), self.elevation.cos());
        vec3(sa * ce, -ca * ce, se)
    }
    fn axes(&self) -> (Vec3, Vec3, Vec3) {
        let d = self.direction();
        let right = vec3(self.azimuth.cos(), self.azimuth.sin(), 0.0);
        let up = d.cross(right);
        let (s, c) = self.roll.sin_cos();
        (right * c + up * s, up * c - right * s, d)
    }
    pub fn distance(&self) -> f32 {
        self.radius / (self.fov * 0.5).sin()
    }
    pub fn position(&self) -> Vec3 {
        self.center + self.direction() * self.distance()
    }
    fn raw(&self, axes: &(Vec3, Vec3, Vec3), p: Vec3) -> Vec3 {
        let q = p - self.center;
        let z = (self.distance() - q.dot(axes.2)).max(self.radius * 1e-3);
        vec3(q.dot(axes.0) / z, -q.dot(axes.1) / z, z)
    }
    /// Place in the picture, and the distance along the view.
    pub fn project(&self, p: Vec3) -> Vec3 {
        let r = self.raw(&self.axes(), p);
        (r.truncate() * self.scale + self.shift).extend(r.z)
    }
    fn all(&self, s: &Shape) -> Vec<Vec3> {
        let a = self.axes();
        s.pos.iter().map(|p| { let r = self.raw(&a, *p); (r.truncate() * self.scale + self.shift).extend(r.z) }).collect()
    }
}

/// The picture at a small size.
#[derive(Clone, Debug)]
pub struct Target {
    pub n: usize,
    /// how much of each pixel the subject covers
    pub mask: Vec<f32>,
    /// CIE Lab
    pub lab: Vec<Vec3>,
}
impl Target {
    pub fn new(i: &RgbaImage, n: usize) -> Target {
        let (w, h) = (i.width() as usize, i.height() as usize);
        let cells: Vec<(f32, Vec3)> = (0..n * n)
            .into_par_iter()
            .map(|p| {
                let (x, y) = (p % n, p / n);
                let (mut c, mut a, mut k) = (Vec3::ZERO, 0.0, 0.0f32);
                for v in y * h / n..((y + 1) * h / n).max(y * h / n + 1) {
                    for u in x * w / n..((x + 1) * w / n).max(x * w / n + 1) {
                        let q = i.get_pixel(u as u32, v as u32);
                        let al = q[3] as f32 / 255.0;
                        c += Vec3::from(color::srgb8_to_linear([q[0], q[1], q[2]])) * al;
                        a += al;
                        k += 1.0;
                    }
                }
                (a / k, lab(if a > 0.0 { c / a } else { Vec3::ZERO }))
            })
            .collect();
        Target { n, mask: cells.iter().map(|c| c.0).collect(), lab: cells.iter().map(|c| c.1).collect() }
    }
    fn bounds(&self) -> Option<(Vec2, Vec2)> {
        let on = || (0..self.n * self.n).filter(|i| self.mask[*i] > 0.5).map(|i| vec2((i % self.n) as f32, (i / self.n) as f32));
        let lo = on().fold(Vec2::INFINITY, Vec2::min);
        let hi = on().fold(Vec2::NEG_INFINITY, Vec2::max) + 1.0;
        (lo.x < hi.x && lo.x.is_finite()).then_some((lo / self.n as f32, hi / self.n as f32))
    }
}
/// Linear RGB to CIE Lab (white = D65): distances there are about what the eye sees.
pub fn lab(c: Vec3) -> Vec3 {
    let x = (0.4124 * c.x + 0.3576 * c.y + 0.1805 * c.z) / 0.9505;
    let y = 0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z;
    let z = (0.0193 * c.x + 0.1192 * c.y + 0.9505 * c.z) / 1.089;
    let f = |t: f32| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let (x, y, z) = (f(x), f(y), f(z));
    vec3(116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z))
}
pub fn unlab(c: Vec3) -> Vec3 {
    let y = (c.x + 16.0) / 116.0;
    let (x, z) = (y + c.y / 500.0, y - c.z / 200.0);
    let g = |t: f32| if t > 0.206_893 { t * t * t } else { (t - 16.0 / 116.0) / 7.787 };
    let (x, y, z) = (g(x) * 0.9505, g(y), g(z) * 1.089);
    vec3(3.2406 * x - 1.5372 * y - 0.4986 * z, -0.9689 * x + 1.8758 * y + 0.0415 * z, 0.0557 * x - 0.204 * y + 1.057 * z)
}

/// Which triangle is seen in each pixel, with its distance; `u32::MAX` = none.
pub fn draw(pts: &[Vec3], tri: &[[u32; 3]], n: usize) -> (Vec<u32>, Vec<f32>) {
    let (mut id, mut depth) = (vec![u32::MAX; n * n], vec![f32::INFINITY; n * n]);
    let k = n as f32;
    for (i, t) in tri.iter().enumerate() {
        let [a, b, c] = t.map(|v| pts[v as usize]);
        let (p, q, r) = (a.truncate() * k - 0.5, b.truncate() * k - 0.5, c.truncate() * k - 0.5);
        let det = (q - p).perp_dot(r - p);
        if det.abs() < 1e-12 || !det.is_finite() {
            continue;
        }
        let (lo, hi) = (p.min(q).min(r), p.max(q).max(r));
        let (x0, x1) = (lo.x.ceil().max(0.0) as usize, hi.x.floor().min(k - 1.0));
        let (y0, y1) = (lo.y.ceil().max(0.0) as usize, hi.y.floor().min(k - 1.0));
        if x1 < 0.0 || y1 < 0.0 {
            continue;
        }
        for y in y0..=y1 as usize {
            for x in x0..=x1 as usize {
                let s = vec2(x as f32, y as f32) - p;
                let (u, v) = (s.perp_dot(r - p) / det, (q - p).perp_dot(s) / det);
                if u < -1e-4 || v < -1e-4 || u + v > 1.0002 {
                    continue;
                }
                let z = a.z + (b.z - a.z) * u + (c.z - a.z) * v;
                if z < depth[y * n + x] {
                    (depth[y * n + x], id[y * n + x]) = (z, i as u32);
                }
            }
        }
    }
    (id, depth)
}

/// The shape in its own colours as a camera sees it, without light, `n` pixels wide and high.
pub fn look(shape: &Shape, eye: &Eye, n: u32) -> RgbaImage {
    let (id, _) = draw(&eye.all(shape), &shape.tri, n as usize);
    let color = |i: u32| { let c = color::linear_to_srgb8(shape.color[i as usize].clamp(Vec3::ZERO, Vec3::ONE).to_array()); image::Rgba([c[0], c[1], c[2], 255]) };
    RgbaImage::from_fn(n, n, |x, y| match id[(y * n + x) as usize] { u32::MAX => image::Rgba([0; 4]), i => color(i) })
}

/// How a model compares with its picture.
#[derive(Clone, Copy, Debug)]
pub struct Likeness {
    /// silhouettes: common area by whole area, 1 = the same
    pub overlap: f32,
    /// average colour difference where both are, in Lab units after allowing for brighter or darker
    /// light: below 10 hard to see, above 25 other colours
    pub color: f32,
    /// one number to rank by, 0 to 1
    pub score: f32,
    pub eye: Eye,
}
fn compare(id: &[u32], colors: &[Vec3], t: &Target) -> (f32, f32) {
    let (mut both, mut any, mut n) = (0.0, 0.0, 0.0f32);
    let mut light = 0.0;
    for (i, m) in id.iter().zip(&t.mask) {
        let on = (*i != u32::MAX) as u32 as f32;
        both += on.min(*m);
        any += on.max(*m);
    }
    let pairs: Vec<(Vec3, Vec3)> = id.iter().enumerate().filter(|(p, i)| **i != u32::MAX && t.mask[*p] > 0.9).map(|(p, i)| (colors[*i as usize], t.lab[p])).collect();
    pairs.iter().for_each(|(a, b)| { light += b.x - a.x; n += 1.0; });
    light = (light / n.max(1.0)).clamp(-25.0, 25.0);
    let diff: f32 = pairs.iter().map(|(a, b)| vec3((b.x - a.x - light) * 0.7, b.y - a.y, b.z - a.z).length().min(80.0)).sum::<f32>() / n.max(1.0);
    (both / any.max(1.0), if n > 0.0 { diff } else { 80.0 })
}
/// One number from silhouettes and colours.
pub fn score(overlap: f32, color: f32) -> f32 {
    (overlap * (1.0 - 0.45 * (color / 50.0).min(1.0))).clamp(0.0, 1.0)
}

struct Search<'a> {
    shape: &'a Shape,
    colors: Vec<Vec3>,
    target: Target,
    bounds: (Vec2, Vec2),
    middle: (Vec3, f32),
}
impl Search<'_> {
    /// Fit the outline box of a view into that of the picture.
    fn placed(&self, azimuth: f32, elevation: f32, roll: f32, fov: f32) -> Eye {
        let mut e = Eye { azimuth, elevation, roll, fov, center: self.middle.0, radius: self.middle.1, scale: 1.0, shift: Vec2::ZERO };
        let (mut lo, mut hi) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        let a = e.axes();
        for p in &self.shape.pos {
            let q = e.raw(&a, *p).truncate();
            (lo, hi) = (lo.min(q), hi.max(q));
        }
        let (have, want) = ((hi - lo).max(Vec2::splat(1e-9)), self.bounds.1 - self.bounds.0);
        e.scale = want.dot(have) / have.length_squared();
        e.shift = (self.bounds.0 + self.bounds.1) * 0.5 - (lo + hi) * 0.5 * e.scale;
        e
    }
    fn rate(&self, e: &Eye) -> (f32, f32, f32) {
        let (id, _) = draw(&e.all(self.shape), &self.shape.tri, self.target.n);
        let (o, c) = compare(&id, &self.colors, &self.target);
        (score(o, c), o, c)
    }
}

/// Find the camera of the picture and measure the likeness. The generator turns models to the front, so
/// views from behind have to be clearly better to win.
pub fn fit(shape: &Shape, picture: &RgbaImage) -> Option<Likeness> {
    fit_near(shape, picture, None)
}
/// The same when it is known about from where the picture was taken: azimuth in radians, 40 degrees to
/// both sides are allowed.
pub fn fit_near(shape: &Shape, picture: &RgbaImage, around: Option<f32>) -> Option<Likeness> {
    let coarse = Target::new(picture, 72);
    let bounds = coarse.bounds()?;
    if shape.tri.is_empty() || shape.color.len() != shape.tri.len() {
        return None;
    }
    let mut s = Search { shape, colors: shape.color.iter().map(|c| lab(*c)).collect(), target: coarse, bounds, middle: shape.bounds() };
    let off = |a: f32| a.sin().atan2(a.cos()).abs();
    let prior = |az: f32| match around {
        None => 0.03 * ((off(az) - 1.8).max(0.0) / 1.3),
        Some(a) => (off(az - a) - 0.7).max(0.0),
    };
    let mut views = vec![];
    for a in 0..24 {
        for e in [-15.0f32, 0.0, 12.0, 25.0, 40.0, 60.0, 85.0] {
            views.push(((a as f32 * 15.0).to_radians(), e.to_radians()));
        }
    }
    let mut rated: Vec<(f32, Eye)> = views.par_iter().map(|(a, e)| { let e = s.placed(*a, *e, 0.0, 0.55); (s.rate(&e).0 - prior(e.azimuth), e) }).collect();
    rated.sort_by(|a, b| b.0.total_cmp(&a.0));
    // follow the best few, each to its own top
    let mut starts: Vec<Eye> = vec![];
    for (_, e) in rated {
        if starts.iter().all(|x| x.direction().dot(e.direction()) < 0.93) {
            starts.push(e);
        }
        if starts.len() == 4 {
            break;
        }
    }
    let climb = |s: &Search, start: Eye, steps: &[f32]| -> (f32, Eye) {
        let mut best = (s.rate(&start).0 - prior(start.azimuth), start);
        for k in steps {
            let step = [8f32.to_radians(), 8f32.to_radians(), 4f32.to_radians(), 0.35, 0.02, 0.02, 0.03].map(|x| x * k);
            for _ in 0..12 {
                let e = best.1;
                // the box is fitted anew when the view turns; place and size then move on their own
                let tries: Vec<Eye> = (0..14)
                    .map(|i| {
                        let d = step[i / 2] * if i % 2 == 0 { 1.0 } else { -1.0 };
                        let turned = |a: f32, el: f32, r: f32, f: f32| {
                            let (was, new) = (s.placed(e.azimuth, e.elevation, e.roll, e.fov), s.placed(a, el, r, f));
                            Eye { scale: new.scale * e.scale / was.scale, shift: new.shift + e.shift - was.shift, ..new }
                        };
                        match i / 2 {
                            0 => turned(e.azimuth + d, e.elevation, e.roll, e.fov),
                            1 => turned(e.azimuth, (e.elevation + d).clamp(-1.5, 1.5), e.roll, e.fov),
                            2 => turned(e.azimuth, e.elevation, (e.roll + d).clamp(-0.35, 0.35), e.fov),
                            3 => turned(e.azimuth, e.elevation, e.roll, (e.fov * (1.0 + d)).clamp(0.08, 1.6)),
                            4 => Eye { shift: e.shift + vec2(d, 0.0), ..e },
                            5 => Eye { shift: e.shift + vec2(0.0, d), ..e },
                            _ => Eye { scale: e.scale * (1.0 + d), shift: (e.shift - 0.5) * (1.0 + d) + 0.5, ..e },
                        }
                    })
                    .collect();
                let top = tries.into_par_iter().map(|e| (s.rate(&e).0 - prior(e.azimuth), e)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
                if top.0 <= best.0 + 1e-5 {
                    break;
                }
                best = top;
            }
        }
        best
    };
    let mut ends: Vec<(f32, Eye)> = starts.iter().map(|e| climb(&s, *e, &[1.0, 0.5])).collect();
    ends.sort_by(|a, b| b.0.total_cmp(&a.0));
    s.target = Target::new(picture, 192);
    let (_, eye) = ends.into_iter().take(2).map(|e| climb(&s, e.1, &[0.5, 0.25, 0.1, 0.04])).max_by(|a, b| a.0.total_cmp(&b.0))?;
    let (score, overlap, color) = s.rate(&eye);
    Some(Likeness { overlap, color, score, eye })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use genga_core::Primitive;

    /// The monkey with a red left half, a green right half and a blue back.
    pub fn monkey() -> Shape {
        let m = Primitive::from_name("monkey").unwrap().build();
        let (t, _) = m.triangulate();
        let tri: Vec<[u32; 3]> = t.iter().map(|t| t.map(|c| m.corner_verts[c as usize])).collect();
        let color = tri.iter().map(|t| { let c = t.iter().map(|v| m.positions[*v as usize]).sum::<Vec3>() / 3.0; if c.y > 0.1 { vec3(0.1, 0.1, 0.8) } else if c.x > 0.0 { vec3(0.8, 0.1, 0.1) } else { vec3(0.1, 0.6, 0.1) } }).collect();
        Shape { pos: m.positions.to_vec(), tri, color }
    }
    /// A picture of a shape with a little light from above.
    pub fn photo(s: &Shape, azimuth: f32, elevation: f32, fov: f32, n: usize) -> (RgbaImage, Eye) {
        let (center, radius) = s.bounds();
        let mut e = Eye { azimuth: azimuth.to_radians(), elevation: elevation.to_radians(), roll: 0.0, fov: fov.to_radians(), center, radius, scale: 1.0, shift: Vec2::splat(0.5) };
        e.scale = 0.42 / (e.fov * 0.5).tan();
        let (id, _) = draw(&e.all(s), &s.tri, n);
        let i = RgbaImage::from_fn(n as u32, n as u32, |x, y| {
            let t = id[y as usize * n + x as usize];
            if t == u32::MAX {
                return image::Rgba([0; 4]);
            }
            let [a, b, c] = s.tri[t as usize].map(|v| s.pos[v as usize]);
            let light = 0.7 + 0.3 * (b - a).cross(c - a).normalize_or_zero().z;
            let [r, g, b] = color::linear_to_srgb8((s.color[t as usize] * light).to_array());
            image::Rgba([r, g, b, 255])
        });
        (i, e)
    }
    #[test]
    fn finds_the_camera() {
        let s = monkey();
        for (az, el, fov) in [(0.0, 5.0, 30.0), (40.0, 20.0, 35.0), (-70.0, 10.0, 20.0), (160.0, 15.0, 30.0)] {
            let (p, _) = photo(&s, az, el, fov, 512);
            let t = std::time::Instant::now();
            let l = fit(&s, &p).unwrap();
            let e = l.eye;
            println!("{az} {el} {fov}: found {:.1} {:.1} {:.1} roll {:.1}, overlap {:.3} color {:.1} score {:.3}, {} ms", e.azimuth.to_degrees(), e.elevation.to_degrees(), e.fov.to_degrees(), e.roll.to_degrees(), l.overlap, l.color, l.score, t.elapsed().as_millis());
            let want = Eye { azimuth: f32::to_radians(az), elevation: f32::to_radians(el), ..e };
            assert!(e.direction().angle_between(want.direction()).to_degrees() < 4.0 && l.overlap > 0.96 && l.color < 11.0);
        }
        // another thing is not alike
        let (p, _) = photo(&s, 30.0, 10.0, 30.0, 512);
        let c = Primitive::from_name("cylinder").unwrap().build();
        let tri: Vec<[u32; 3]> = c.triangulate().0.iter().map(|t| t.map(|k| c.corner_verts[k as usize])).collect();
        let l = fit(&Shape { pos: c.positions.to_vec(), color: vec![vec3(0.1, 0.1, 0.8); tri.len()], tri }, &p).unwrap();
        assert!(l.score < 0.6, "{l:?}");
    }
    #[test]
    fn colours_there_and_back() {
        for c in [vec3(0.0, 0.0, 0.0), vec3(1.0, 1.0, 1.0), vec3(0.2, 0.5, 0.04)] {
            assert!(unlab(lab(c)).distance(c) < 2e-3);
        }
        assert!((lab(Vec3::ONE).x - 100.0).abs() < 0.01);
    }
}
