//! From picture positions to rays and back.

use crate::{math::*, sampling, types::*};

#[derive(Clone, Copy)]
pub struct CameraRay {
    pub o: V3,
    pub d: V3,
    pub near: f32,
    pub far: f32,
    /// cone around the ray: width at the start, growth per metre
    pub width: f32,
    pub spread: f32,
}

impl Camera {
    /// `pixel` from the top left, `lens` two random numbers (or none: pinhole).
    #[inline(always)]
    pub fn ray(&self, pixel: V2, size: V2, lens: Option<V2>) -> CameraRay {
        let ndc = v2(pixel.x / size.x * 2.0 - 1.0, 1.0 - pixel.y / size.y * 2.0);
        let c = v2(ndc.x * self.half.x + self.shift.x, ndc.y * self.half.y + self.shift.y);
        let across = 2.0 * self.half.y / size.y * self.detail;
        if self.kind == CAMERA_PANO {
            // the whole picture is 360 by 180 degrees; the middle looks along -Z
            let (lon, lat) = (ndc.x * PI, ndc.y * PI * 0.5);
            let d = v3(sin(lon) * cos(lat), sin(lat), -cos(lon) * cos(lat));
            return CameraRay { o: self.to_world.point(V3::ZERO), d: self.to_world.vector(d).normalize(), near: self.clip_start, far: self.clip_end, width: 0.0, spread: PI / size.y * self.detail };
        }
        let ortho = self.kind == CAMERA_ORTHO;
        let (mut o, mut d) = if ortho { (v3(c.x, c.y, 0.0), v3(0.0, 0.0, -1.0)) } else { (V3::ZERO, v3(c.x, c.y, -1.0)) };
        if let (Some(u), true) = (lens, self.aperture > 0.0) {
            let focus = o + d * self.focus;
            let a = self.aperture_point(u) * self.aperture;
            o += v3(a.x, a.y, 0.0);
            d = (focus - o) * (1.0 / self.focus);
        }
        let k = d.length();
        CameraRay {
            o: self.to_world.point(o),
            d: self.to_world.vector(d * (1.0 / k)).normalize(),
            // the clip planes are flat
            near: self.clip_start * k,
            far: self.clip_end * k,
            width: if ortho { across } else { 0.0 },
            spread: if ortho { 0.0 } else { across / k },
        }
    }
    /// Unit aperture: round, or a polygon with `blades` corners.
    #[inline(always)]
    fn aperture_point(&self, u: V2) -> V2 {
        let mut a = if self.blades < 3 {
            sampling::disk(u)
        } else {
            let n = self.blades as f32;
            let k = min(floor(u.x * n), n - 1.0);
            let x = u.x * n - k;
            // even points in one triangle of the fan
            let (r, w) = (safe_sqrt(u.y), TAU / n);
            let (a0, a1) = (k * w, (k + 1.0) * w);
            let (p, q) = (v2(cos(a0), sin(a0)), v2(cos(a1), sin(a1)));
            p.lerp(q, x) * r
        };
        if self.aperture_rotation != 0.0 {
            let (s, c) = (sin(self.aperture_rotation), cos(self.aperture_rotation));
            a = v2(a.x * c - a.y * s, a.x * s + a.y * c);
        }
        a.x /= max(self.aperture_ratio, 1e-3);
        a
    }
    /// Where a world point lies in the picture (pixels from the top left), now or one frame ago.
    /// `infinite`: `p` is a direction.
    #[inline(always)]
    pub fn project(&self, p: V3, infinite: bool, previous: bool, size: V2) -> V2 {
        let (m, half) = if previous { (&self.previous, self.previous_half) } else { (&self.to_camera, self.half) };
        let v = if infinite { m.vector(p) } else { m.point(p) };
        if self.kind == CAMERA_PANO {
            let d = v.normalize();
            return v2((atan2(d.x, -d.z) / PI * 0.5 + 0.5) * size.x, (0.5 - asin(d.y) / PI) * size.y);
        }
        let z = if self.kind == CAMERA_ORTHO { 1.0 } else { max(-v.z, 1e-6) };
        let x = (v.x / z - self.shift.x) / half.x;
        let y = (v.y / z - self.shift.y) / half.y;
        v2((x * 0.5 + 0.5) * size.x, (0.5 - y * 0.5) * size.y)
    }
    /// Metres in front of the camera.
    #[inline(always)]
    pub fn depth(&self, p: V3) -> f32 {
        if self.kind == CAMERA_PANO { self.to_camera.point(p).length() } else { -self.to_camera.point(p).z }
    }
}
