//! Pictures painted by formula: irises, eye whites, skin, hair, cloth. Colours in here are sRGB 0..1.

use super::{geo::*, head::{EAR, HeadShape}, spec::*};
use genga_core::*;
use rayon::prelude::*;
use std::f32::consts::TAU;

/// sRGB from linear
pub fn screen(c: Rgb) -> Vec3 {
    Vec3::from(c.map(color::linear_to_srgb))
}
pub fn linear(c: Vec3) -> Rgb {
    c.clamp(Vec3::ZERO, Vec3::ONE).to_array().map(color::srgb_to_linear)
}
/// Paint `w` x `h` pixels; `at(u, v)` with v up, returns colour and alpha.
pub fn paint(w: usize, h: usize, at: impl Fn(f32, f32) -> Vec4 + Sync) -> Image {
    let mut px = vec![0u8; w * h * 4];
    px.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            // four samples per pixel
            let mut c = Vec4::ZERO;
            for (dx, dy) in [(0.25, 0.375), (0.75, 0.125), (0.25, 0.875), (0.75, 0.625)] {
                c += at((x as f32 + dx) / w as f32, 1.0 - (y as f32 + dy) / h as f32).clamp(Vec4::ZERO, Vec4::ONE);
            }
            let c = c * 0.25;
            for k in 0..4 {
                row[x * 4 + k] = (c[k] * 255.0 + 0.5) as u8;
            }
        }
    });
    pack(&px, w, h)
}
/// Pixels (RGBA, sRGB) as a picture of the document.
pub fn pack(px: &[u8], w: usize, h: usize) -> Image {
    let mut png = vec![];
    let enc = image::codecs::png::PngEncoder::new_with_quality(&mut png, image::codecs::png::CompressionType::Fast, image::codecs::png::FilterType::Sub);
    image::ImageEncoder::write_image(enc, px, w as u32, h as u32, image::ExtendedColorType::Rgba8).expect("memory is large enough");
    Image { packed: png.into(), ..Default::default() }
}
fn over(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a.lerp(b, t.clamp(0.0, 1.0))
}
fn disc(p: Vec2, c: Vec2, r: Vec2, soft: f32) -> f32 {
    let d = ((p - c) / r).length();
    smoothstep(1.0 + soft, 1.0 - soft, d)
}

/// An iris, as large as the picture.
pub fn iris(e: &Eyes, side: usize, style: Style) -> Image {
    let main = screen(e.color[side]);
    let low = screen(e.color2[side]);
    let hsv = |c: Vec3, s: f32, v: f32| { let [h, a, b] = color::rgb_to_hsv(c.to_array()); Vec3::from(color::hsv_to_rgb([h, (a * s).min(1.0), (b * v).min(1.0)])) };
    let dark = hsv(main, 1.15, 0.34);
    let deep = hsv(main, 1.1, 0.16);
    if e.shape == EyeShape::Dot {
        return paint(64, 64, move |_, _| deep.lerp(Vec3::ZERO, 0.4).extend(1.0));
    }
    let real = style == Style::SemiReal;
    let pupil = e.pupil;
    paint(512, 512, move |u, v| {
        let p = vec2(u * 2.0 - 1.0, v * 2.0 - 1.0);
        let r = p.length();
        // dark above, lighter below, in three soft steps
        let t = p.y * 0.5 + 0.5;
        let mut c = over(low, main, smoothstep(0.10, 0.44, t));
        c = over(c, dark, smoothstep(0.52, 0.80, t) * 0.90);
        let arc = bell((r - 0.62) / 0.15) * smoothstep(-0.10, -0.62, p.y);
        c = over(c, hsv(low, 0.80, 1.22), arc * 0.55);
        // pupil
        let q = p - vec2(0.0, 0.03);
        let mut hole = match pupil {
            Pupil::Round => smoothstep(1.05, 0.93, (q / vec2(0.40, 0.44)).length()),
            Pupil::Slit => smoothstep(1.1, 0.9, (q / vec2(0.13 * (1.0 - (q.y / 0.72).powi(2)).max(0.0).sqrt().max(0.02), 0.72)).length().min(9.0) * if q.y.abs() < 0.72 { 1.0 } else { 9.0 }),
            Pupil::Star => star(q, 0.46, 5),
            Pupil::Heart => heart(q / 0.44),
            Pupil::Ring => bell((q.length() - 0.33) / 0.075),
            Pupil::None => 0.0,
        };
        if real {
            hole = smoothstep(1.04, 0.96, q.length() / 0.36);
        }
        c = over(c, deep, hole * 0.94);
        // the ring around it, thicker above
        let edge = smoothstep(0.84 - 0.12 * smoothstep(0.0, 0.9, p.y), 0.95, r);
        c = over(c, deep, edge * 0.96);
        // light: one large spot from the upper left, one small one across
        let glow = if real { disc(p, vec2(-0.24, 0.34), vec2(0.13, 0.13), 0.10) } else { disc(p, vec2(-0.20, 0.46), vec2(0.25, 0.20), 0.06).max(disc(p, vec2(0.36, -0.44), vec2(0.12, 0.09), 0.12) * 0.75) };
        c = over(c, Vec3::ONE, glow);
        c.extend(1.0)
    })
}
/// Five points, 1 inside.
pub fn star(p: Vec2, r: f32, n: u32) -> f32 {
    let k = TAU / n as f32;
    let a = (p.x.atan2(p.y) + k * 0.5).rem_euclid(k) - k * 0.5;
    let d = p.length();
    // straight edges between a tip and a dent
    let (tip, dent) = (r, r * 0.45);
    let (x, y) = (d * a.abs().cos(), d * a.abs().sin());
    let (dx, dy) = (dent * (k * 0.5).cos() - tip, dent * (k * 0.5).sin());
    let side = (x - tip) * dy - y * dx;
    smoothstep(0.03 * r, -0.03 * r, side / (dx * dx + dy * dy).sqrt())
}
pub fn heart(p: Vec2) -> f32 {
    let (x, y) = (p.x.abs() * 1.1, p.y * 1.1 + 0.12 - 0.0);
    let d = x * x + (y - 0.62 * x.sqrt() * x.max(0.001).powf(0.17)).powi(2);
    smoothstep(1.05, 0.95, d)
}

/// The white of an eye with the shadow of the lid.
pub fn white(style: Style) -> Image {
    let shade = if style == Style::Cartoon { 0.0 } else { 1.0 };
    paint(64, 128, move |u, v| {
        let t = smoothstep(0.50, 0.70, v + 0.05 * (u - 0.5).abs()) * shade;
        let c = Vec3::new(1.0, 0.995, 0.99).lerp(vec3(0.76, 0.76, 0.86), t);
        c.extend(1.0)
    })
}

/// What the light side of the face is multiplied with: blush, the shadow under the nose, lips,
/// freckles, scars, lines of age.
pub fn face(h: &HeadShape, p: &Person) -> Image {
    let e = h.eye;
    let f = p.face.clone();
    let skin = screen(p.skin);
    let light = skin.dot(vec3(0.3, 0.6, 0.1));
    // redder and a little darker than the skin
    let rose = vec3(1.0, lerp(0.70, 0.60, light), lerp(0.72, 0.60, light));
    let shade = vec3(0.90, 0.70, 0.64);
    let real = p.style == Style::SemiReal;
    let lips = f.lips.map(|l| screen(l) / skin.max(Vec3::splat(0.05))).unwrap_or(if real { vec3(0.90, 0.62, 0.60) } else { vec3(0.99, 0.86, 0.85) });
    let (mz, mw) = (h.mouth_z, h.mouth_w);
    let nose_z = if real { 0.246 } else { 0.243 } + h.nose_like[2];
    let nose_w = h.nose_like[1].sqrt();
    let male = p.male;
    let stubble = p.hair.beard == Beard::Stubble;
    paint(1024, 1024, move |u, v| {
        let (x, z) = (u - 0.5, v * 1.3 - 0.2);
        let ax = x.abs();
        let mut c = Vec3::ONE;
        if (u - EAR.x).abs() < 0.06 && (v - EAR.y).abs() < 0.10 {
            // the two hollows of the ear; + = to the back
            let q = vec2((u - EAR.x) / 0.055, (v - EAR.y) / 0.095);
            let fold = smoothstep(1.06, 0.98, ((q - vec2(0.10, 0.42)) / vec2(0.46 - 0.30 * (q.y - 0.42), 0.26)).length());
            let deep = smoothstep(1.06, 0.98, ((q - vec2(0.02, -0.10)) / vec2(0.44, 0.30)).length()).max(smoothstep(1.08, 0.96, ((q - vec2(-0.20, -0.34)) / vec2(0.26, 0.24)).length()));
            return over(c, shade, fold.max(deep) * 0.72).extend(1.0);
        }
        if z < -0.05 || z > 0.95 || ax > 0.42 {
            return c.extend(1.0);
        }
        // the shade of the hair on the forehead
        c = over(c, vec3(0.95, 0.80, 0.74), smoothstep(0.66, 0.80, z + 0.10 * (ax / 0.3).powi(2)) * if matches!(p.hair.style, HairStyle::Bald | HairStyle::Buzz) { 0.0 } else { 0.5 });
        // cheeks: soft oval with a few slanted strokes
        let q = vec2((ax - e.x - 0.028) / 0.094, (z - (e.z - e.down - 0.060)) / 0.050);
        c = over(c, rose, bell(q.length()) * f.blush * 0.32);
        let k = (q.x * 3.2 + q.y * 0.9).clamp(-2.4, 2.4);
        let stroke = smoothstep(0.13, 0.04, (k - k.round()).abs()) * smoothstep(0.42, 0.24, (q.y + 0.12 * k.round().abs()).abs());
        c = over(c, vec3(0.94, 0.68, 0.62), stroke * smoothstep(0.18, 0.70, f.blush) * 0.42 * (1.0 - real as u8 as f32));
        // tip of the nose and the shadow under it, to the right of the light
        let n = vec2(x - 0.006, z - nose_z - 0.004);
        if real {
            c = over(c, shade, bell((ax - 0.022) / 0.010) * bell((z - nose_z + 0.002) / 0.007) * 0.85);
            c = over(c, shade, bell((ax - 0.046) / 0.007) * bell((z - 0.266) / 0.016) * 0.30);
        } else {
            // hardly a nose: a small slanted spot beside the tip
            let q = vec2(n.x - 0.004 - 0.45 * n.y, n.y - 0.002) / (vec2(0.0062 * nose_w, 0.0135) * f.nose.max(0.4).sqrt());
            c = over(c, shade * 0.93, smoothstep(1.12, 0.92, q.length()) * 0.85);
        }
        // lips, and the shade below the lower one
        let k = (x / (mw * 0.92)).clamp(-1.0, 1.0);
        let arc = (1.0 - k * k).max(0.0);
        let up = lerp(0.010, 0.019, real as u8 as f32) * arc.powf(0.7) * (1.0 - 0.18 * bell(x / 0.010));
        let lo = lerp(0.012, 0.025, real as u8 as f32) * arc.powf(0.6);
        let inside = smoothstep(-0.0015, 0.0015, (z - (mz - lo)).min(mz + up - z)) * (ax < mw * 0.92) as u8 as f32;
        let strength = if f.lips.is_some() { 0.95 } else if real { 0.75 } else { 0.22 * (1.0 - male * 0.85) };
        c = over(c, lips, inside * strength);
        c = over(c, shade, bell(x / (mw * 0.36)) * bell((z - (mz - lo - 0.013)) / 0.0045) * lerp(0.20, 0.30, male));
        if stubble {
            // jaw, chin and above the lip
            let jaw = smoothstep(0.30, 0.17, z - 1.05 * (ax - 0.13).max(0.0)) * (1.0 - bell((z - mz) / 0.016) * bell(x / (mw * 0.8)));
            let grain = noise(vec3(x * 150.0, z * 150.0, 1.0), 91) * 0.5 + 0.5;
            c = over(c, vec3(0.72, 0.72, 0.76), jaw * (0.30 + 0.45 * grain));
        }
        if f.freckles > 0.0 {
            let g = vec2(x, z) * 62.0;
            let i = g.floor();
            let r = |k: u32| noise(vec3(i.x + 0.5, i.y + 0.5, 0.5), 77 + k) * 0.5 + 0.5;
            let spot = smoothstep(0.24, 0.12, (g - i - vec2(0.25 + 0.5 * r(1), 0.25 + 0.5 * r(2))).length()) * (r(3) > 0.42) as u8 as f32;
            let area = bell((ax - 0.12) / 0.11) * bell((z - 0.292) / 0.034);
            c = over(c, vec3(0.80, 0.58, 0.46), spot * smoothstep(0.35, 0.6, area) * f.freckles * 0.8);
        }
        if f.wrinkles > 0.0 {
            // from the nose to the corner of the mouth, under the eyes, on the forehead
            let t = ((z - 0.17) / 0.085).clamp(0.0, 1.0);
            let fold = 0.052 + 0.060 * (1.0 - t).powf(1.3);
            let l1 = smoothstep(0.0034, 0.0010, (ax - fold).abs()) * smoothstep(0.158, 0.185, z) * smoothstep(0.262, 0.235, z);
            let bag = e.z - e.down - 0.026 - 0.012 * (1.0 - ((ax - e.x) / 0.085).powi(2)).max(0.0);
            let l2 = smoothstep(0.0030, 0.0008, (z - bag).abs()) * smoothstep(0.085, 0.05, (ax - e.x).abs());
            let mut l3 = 0.0f32;
            for (k, zf) in [(0.0, 0.70), (1.0, 0.735)] {
                l3 = l3.max(smoothstep(0.0028, 0.0008, (z - zf - 0.006 * (x * 22.0 + k).cos()).abs()) * smoothstep(0.16 - 0.03 * k, 0.09, ax));
            }
            let crow = (0..3).map(|i| { let a = (i as f32 - 1.0) * 0.42; let q = vec2(ax - e.x - e.half - 0.030, z - e.z - 0.01); let along = q.x * a.cos() + q.y * a.sin(); let off = q.y * a.cos() - q.x * a.sin(); smoothstep(0.0028, 0.0006, off.abs()) * smoothstep(0.0, 0.008, along) * smoothstep(0.042, 0.026, along) }).fold(0.0, f32::max);
            c = over(c, vec3(0.80, 0.60, 0.54), (l1.max(l2 * 0.8).max(l3 * 0.8).max(crow)) * f.wrinkles.sqrt());
        }
        if let Some(s) = &f.scar {
            let (a, b, w) = match &**s {
                "eye" => (vec2(-e.x + 0.026, 0.60), vec2(-e.x - 0.022, 0.255), 0.0062),
                "nose" => (vec2(-0.105, 0.318), vec2(0.105, 0.326), 0.0055),
                _ => (vec2(0.150, 0.292), vec2(0.262, 0.238), 0.0058),
            };
            let q = vec2(x, z);
            let t = ((q - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            let d = (q - a.lerp(b, t)).length() / (w * (1.0 - (2.0 * t - 1.0).powi(4)).max(0.05));
            c = over(c, vec3(0.86, 0.55, 0.52), smoothstep(1.1, 0.8, d));
            c = over(c, vec3(1.0, 0.86, 0.84), smoothstep(0.45, 0.25, d));
        }
        c.extend(1.0)
    })
}

/// Hair: v runs from the crown (1) down; the shine sits at `ring`, `tips` is how far the second colour
/// climbs. Strand lines run along v.
pub fn hair(main: Rgb, tip: Rgb, tips: f32, shine: f32, seed: u32) -> Image {
    let (a, b) = (screen(main), screen(tip));
    let lum = a.dot(vec3(0.3, 0.6, 0.1));
    let glow = {
        let [h, s, v] = color::rgb_to_hsv(a.to_array());
        Vec3::from(color::hsv_to_rgb([h, s * lerp(0.86, 0.42, lum), (v * 1.28 + 0.13).min(1.0)]))
    };
    let deep = { let [h, s, v] = color::rgb_to_hsv(a.to_array()); Vec3::from(color::hsv_to_rgb([h, (s * 1.12).min(1.0), v * 0.80])) };
    paint(512, 1024, move |u, v| {
        // one calm colour
        let strand = noise(vec3(u * 34.0, v * 1.2, 0.0), seed);
        let mut c = a.lerp(b, smoothstep(tips, tips - 0.42, v + strand * 0.03));
        c = over(c, deep, smoothstep(0.86, 1.0, v) * 0.35);
        // light: few narrow strokes that follow the hair, two of three places stay empty
        let cell = u * 26.0;
        let (i, f) = (cell.floor(), cell.fract());
        let r = |k: u32| noise(vec3(i + 0.5, 0.5, 0.5), seed + 11 + k) * 0.5 + 0.5;
        if r(0) > 0.66 {
            let (mid, long) = (0.705 + 0.130 * (r(1) - 0.5), 0.028 + 0.050 * r(2));
            let k = (v - mid) / long;
            let w = 0.17 * (1.0 - k * k).max(0.0) * (0.6 + 0.6 * r(3));
            c = over(c, glow, smoothstep(w, w * 0.6, (f - 0.5 - 0.22 * k * (r(4) - 0.5)).abs()) * (k.abs() < 1.0) as u8 as f32 * shine * 0.75);
        }
        c.extend(1.0)
    })
}

/// Cloth: one repeat of a print. `None` for plain cloth.
pub fn cloth(print: Print, main: Rgb, second: Rgb, seed: u32) -> Option<Image> {
    let (a, b) = (screen(main), screen(second));
    let line = |t: f32, w: f32| smoothstep(w + 0.004, w - 0.004, (t.rem_euclid(1.0) - 0.5).abs());
    let f: Box<dyn Fn(f32, f32) -> Vec3 + Sync> = match print {
        Print::Plain => return None,
        Print::Stripes => Box::new(move |_, v| over(a, b, line(v * 16.0, 0.25))),
        Print::WideStripes => Box::new(move |_, v| over(a, b, line(v * 6.0, 0.25))),
        Print::Checks => Box::new(move |u, v| over(a, b, ((line(u * 14.0, 0.25) - line(v * 14.0, 0.25)).abs()).min(1.0))),
        Print::Tartan => Box::new(move |u, v| {
            let c = over(a, a * 0.62, line(u * 10.0, 0.25) * 0.55);
            let c = over(c, c * 0.62, line(v * 8.0, 0.25) * 0.55);
            let c = over(c, b, line(u * 10.0 + 0.5, 0.032) * 0.85);
            over(c, b, line(v * 8.0 + 0.5, 0.032) * 0.85)
        }),
        Print::Dots => Box::new(move |u, v| {
            let g = vec2(u * 22.0, v * 18.0);
            let row = g.y.floor();
            let q = vec2((g.x + 0.5 * row.rem_euclid(2.0)).rem_euclid(1.0) - 0.5, g.y.rem_euclid(1.0) - 0.5);
            over(a, b, smoothstep(0.24, 0.21, q.length()))
        }),
        Print::Flowers => Box::new(move |u, v| {
            let g = vec2(u * 11.0, v * 9.0);
            let mut c = a;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let i = g.floor() + vec2(dx as f32, dy as f32);
                    let j = vec2(i.x.rem_euclid(11.0), i.y.rem_euclid(9.0));
                    let r = |k: u32| noise(vec3(j.x + 0.5, j.y + 0.5, 0.5), seed + 31 * k) * 0.5 + 0.5;
                    let q = g - i - vec2(0.2 + 0.6 * r(1), 0.2 + 0.6 * r(2));
                    let size = 0.24 + 0.20 * r(3);
                    let ang = q.y.atan2(q.x) + r(4) * TAU;
                    let petal = size * (0.62 + 0.38 * (ang * 2.5).cos().abs().powf(0.6));
                    let d = q.length();
                    let shade = over(b, b * 0.8, smoothstep(petal * 0.5, 0.0, d));
                    c = over(c, shade, smoothstep(petal + 0.02, petal - 0.02, d));
                    c = over(c, vec3(1.0, 0.86, 0.42), smoothstep(size * 0.24, size * 0.18, d));
                }
            }
            c
        }),
        Print::Border => Box::new(move |_, v| over(a, b, smoothstep(0.105, 0.10, v) * smoothstep(0.02, 0.025, v) + line(v * 1.0 + 0.36, 0.006))),
        Print::Gradient => Box::new(move |_, v| over(b, a, smoothstep(0.02, 0.9, v))),
        Print::Camouflage => Box::new(move |u, v| {
            // wraps around
            let q = vec3((u * TAU).cos() * 1.9, (u * TAU).sin() * 1.9, v * 7.0);
            let n = noise(q * 1.3, seed) + 0.5 * noise(q * 2.7, seed + 1);
            let c = over(a, b, smoothstep(0.10, 0.12, n));
            over(c, a * 0.6, smoothstep(0.24, 0.26, noise(q * 1.5, seed + 2) + 0.4 * noise(q * 3.0, seed + 3)))
        }),
        // one large sign, on the chest: see `sign`
        Print::Star | Print::Heart | Print::Number => return None,
    };
    Some(paint(1024, 1024, move |u, v| f(u, v).extend(1.0)))
}
/// The picture of a sign is this much larger than the sign.
pub const SIGN: f32 = 1.45;
/// A sign for the chest on a ground of the cloth's colour.
pub fn sign(print: Print, c: Rgb, ground: Rgb, seed: u32) -> Option<Image> {
    let (c, ground) = (screen(c), screen(ground));
    let seg = |p: Vec2, a: Vec2, b: Vec2| { let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0); (p - a.lerp(b, t)).length() };
    Some(paint(512, 512, move |u, v| {
        let p = vec2(u * 2.0 - 1.0, v * 2.0 - 1.0) * SIGN;
        let on = match print {
            Print::Star => star(p, 0.92, 5),
            Print::Heart => heart(p / 0.86),
            Print::Number => {
                // two digits of seven bars
                const BARS: [u8; 10] = [0b1110111, 0b0100100, 0b1011101, 0b1101101, 0b0101110, 0b1101011, 0b1111011, 0b0100101, 0b1111111, 0b1101111];
                let n = 10 + seed % 89;
                let mut d = 9.0f32;
                for (k, digit) in [n / 10, n % 10].iter().enumerate() {
                    let q = p - vec2(-0.45 + 0.9 * k as f32, 0.0);
                    let (w, h) = (0.26, 0.62);
                    let ends = [(vec2(-w, h), vec2(w, h)), (vec2(-w, h), vec2(-w, 0.0)), (vec2(w, h), vec2(w, 0.0)), (vec2(-w, 0.0), vec2(w, 0.0)), (vec2(-w, 0.0), vec2(-w, -h)), (vec2(w, 0.0), vec2(w, -h)), (vec2(-w, -h), vec2(w, -h))];
                    for (i, (a, b)) in ends.iter().enumerate() {
                        if BARS[*digit as usize] >> i & 1 == 1 {
                            d = d.min(seg(q, *a, *b));
                        }
                    }
                }
                smoothstep(0.125, 0.105, d)
            }
            _ => 0.0,
        };
        ground.lerp(c, on).extend(1.0)
    }))
}
