//! Plain bodies in a neutral pose, seen from any side: the painter takes the pose from them.

use super::*;
use genga_core::{color, glam::{Vec2, vec2}};
use rayon::prelude::*;

/// A round cone from one point to another; what stands beside the middle is there twice.
pub type Limb = ([f32; 3], [f32; 3], f32, f32);

pub const HUMAN: &[Limb] = &[
    // trunk, hips, neck, head
    ([0.0, 0.0, 1.02], [0.0, 0.0, 1.38], 0.135, 0.15),
    ([0.0, 0.0, 0.95], [0.0, 0.0, 0.95], 0.14, 0.14),
    ([0.0, 0.0, 1.45], [0.0, 0.0, 1.56], 0.055, 0.05),
    ([0.0, -0.01, 1.68], [0.0, -0.01, 1.74], 0.095, 0.10),
    // arm, palm down, four fingers and the thumb
    ([0.16, 0.0, 1.42], [0.35, 0.0, 1.19], 0.06, 0.045),
    ([0.35, 0.0, 1.19], [0.53, 0.0, 0.98], 0.043, 0.033),
    ([0.55, -0.02, 0.955], [0.59, -0.02, 0.91], 0.03, 0.028),
    ([0.59, -0.05, 0.905], [0.64, -0.055, 0.85], 0.012, 0.010),
    ([0.60, -0.028, 0.90], [0.655, -0.03, 0.835], 0.012, 0.010),
    ([0.60, -0.005, 0.90], [0.65, -0.003, 0.835], 0.012, 0.010),
    ([0.59, 0.018, 0.90], [0.635, 0.024, 0.85], 0.011, 0.009),
    ([0.565, -0.05, 0.94], [0.58, -0.09, 0.90], 0.012, 0.011),
    // leg and foot
    ([0.09, 0.0, 0.92], [0.12, 0.0, 0.50], 0.085, 0.055),
    ([0.12, 0.0, 0.50], [0.14, 0.0, 0.10], 0.052, 0.04),
    ([0.14, 0.0, 0.05], [0.15, -0.15, 0.035], 0.045, 0.035),
];
const BEAST: &[Limb] = &[
    // trunk, neck, head, muzzle, tail, ear
    ([0.0, -0.40, 0.80], [0.0, 0.40, 0.80], 0.17, 0.165),
    ([0.0, -0.42, 0.86], [0.0, -0.62, 1.10], 0.115, 0.10),
    ([0.0, -0.68, 1.20], [0.0, -0.68, 1.20], 0.15, 0.15),
    ([0.0, -0.78, 1.17], [0.0, -0.93, 1.12], 0.075, 0.05),
    ([0.0, 0.52, 0.86], [0.0, 0.98, 0.92], 0.05, 0.03),
    ([0.07, -0.62, 1.32], [0.10, -0.60, 1.42], 0.035, 0.015),
    // front leg and paw, hind leg and paw
    ([0.13, -0.40, 0.72], [0.13, -0.40, 0.40], 0.085, 0.06),
    ([0.13, -0.40, 0.40], [0.13, -0.40, 0.07], 0.055, 0.05),
    ([0.13, -0.42, 0.045], [0.13, -0.48, 0.04], 0.052, 0.045),
    ([0.13, 0.42, 0.72], [0.13, 0.42, 0.40], 0.10, 0.062),
    ([0.13, 0.42, 0.40], [0.13, 0.42, 0.07], 0.055, 0.05),
    ([0.13, 0.40, 0.045], [0.13, 0.34, 0.04], 0.052, 0.045),
];
const BIRD: &[Limb] = &[
    // trunk, neck, head, beak, tail
    ([0.0, 0.05, 0.52], [0.0, -0.12, 0.66], 0.17, 0.15),
    ([0.0, -0.16, 0.72], [0.0, -0.20, 0.86], 0.09, 0.08),
    ([0.0, -0.21, 0.93], [0.0, -0.21, 0.93], 0.10, 0.10),
    ([0.0, -0.30, 0.92], [0.0, -0.40, 0.90], 0.035, 0.012),
    ([0.0, 0.20, 0.48], [0.0, 0.48, 0.44], 0.08, 0.05),
    // wing
    ([0.14, -0.05, 0.68], [0.42, 0.02, 0.60], 0.05, 0.04),
    ([0.42, 0.02, 0.60], [0.62, 0.10, 0.44], 0.04, 0.02),
    ([0.30, 0.04, 0.58], [0.44, 0.12, 0.40], 0.04, 0.02),
    // leg and toes
    ([0.08, 0.0, 0.40], [0.08, 0.0, 0.04], 0.035, 0.022),
    ([0.08, -0.02, 0.02], [0.08, -0.12, 0.015], 0.02, 0.014),
    ([0.08, -0.02, 0.02], [0.13, -0.10, 0.015], 0.018, 0.012),
    ([0.08, -0.02, 0.02], [0.03, -0.10, 0.015], 0.018, 0.012),
];

/// The main colour of what a picture shows. A body in this colour does no harm where the painter copies it.
pub fn tint(subject: &RgbaImage) -> Vec3 {
    let mut bins: BTreeMap<[u8; 3], (usize, Vec3)> = BTreeMap::new();
    for p in subject.pixels().filter(|p| p[3] > 200) {
        let b = bins.entry([p[0] / 40, p[1] / 40, p[2] / 40]).or_default();
        *b = (b.0 + 1, b.1 + vec3(p[0] as f32, p[1] as f32, p[2] as f32));
    }
    bins.values().max_by_key(|b| b.0).map_or(Vec3::splat(180.0), |b| b.1 / b.0 as f32).max(Vec3::splat(60.0))
}
/// How long the legs of a figure are against its height, read from its outline from the front.
pub fn legs(view: &RgbaImage) -> f32 {
    let (w, h) = view.dimensions();
    let on = |x: u32, y: u32| view.get_pixel(x, y)[3] > 128;
    let rows: Vec<u32> = (0..h).filter(|y| (0..w).any(|x| on(x, *y))).collect();
    let (Some(top), Some(bottom)) = (rows.first(), rows.last()) else { return 0.47 };
    let tall = (bottom - top + 1) as f32;
    // from the ground up until nothing is free between left and right
    let free = |y: u32| { let x: Vec<u32> = (0..w).filter(|x| on(*x, y)).collect(); x.windows(2).any(|p| p[1] - p[0] > 2 + w / 200) };
    let y = (*top..bottom - (tall * 0.04) as u32).rev().find(|y| !free(*y)).unwrap_or(*top);
    ((bottom - y) as f32 / tall).clamp(0.1, 0.5)
}
/// The head of a figure with what is around it, enlarged.
pub fn head(view: &RgbaImage) -> RgbaImage {
    genga_gen::picture::square(view, head_box(view))
}
/// The upper quarter of a figure, or more when the head is larger: left, top and side in pixels.
pub fn head_box(view: &RgbaImage) -> [f32; 3] {
    let on: Vec<(u32, u32)> = view.enumerate_pixels().filter(|p| p.2[3] > 128).map(|p| (p.0, p.1)).collect();
    let (top, bottom) = (on.iter().map(|p| p.1).min().unwrap_or(0) as f32, on.iter().map(|p| p.1).max().unwrap_or(1) as f32);
    let mut side = (bottom - top) * 0.27;
    // a goblin is one third head, and its ears are wider than its shoulders
    if let Some(h) = genga_gen::faces::head(view) {
        side = side.max(1.3 * (h.hi.y * view.height() as f32 - top)).max(1.08 * (h.hi.x - h.lo.x) * view.width() as f32);
    }
    let side = side.min((bottom - top) * 1.1);
    let skull: Vec<f32> = on.iter().filter(|p| (p.1 as f32) < top + side * 0.5).map(|p| p.0 as f32).collect();
    let middle = skull.iter().sum::<f32>() / skull.len().max(1) as f32;
    [middle - side * 0.5, top - side * 0.08, side]
}
/// The body of a kind as a picture on white. Degrees: 0 = its front, 90 = its left side, and how far above.
/// `legs`: how long they are, for people with other proportions.
pub fn picture(kind: Kind, around: f32, above: f32, legs: f32, tint: Vec3, size: u32) -> RgbaImage {
    // of a grown-up 0.9 of 1.84 m; whoever has short legs has a big head
    let (hips, rest) = (0.9, 0.94);
    let short = if kind == Kind::Human { (legs * rest / (hips * (1.0 - legs))).clamp(0.2, 1.0) } else { 1.0 };
    let limbs: Vec<(Vec3, Vec3, f32, f32)> = match kind {
        Kind::Human => HUMAN,
        Kind::Bird => BIRD,
        _ => BEAST,
    }
    .iter()
    .map(|(a, b, r, q)| {
        let at = |p: &[f32; 3]| vec3(p[0], p[1], if p[2] < hips && p[0] < 0.2 { p[2] * short } else { p[2] - hips * (1.0 - short) });
        let head = if kind == Kind::Human && a[2] > 1.6 { 1.0 + (1.0 - short) * 0.9 } else { 1.0 };
        (at(a) + Vec3::Z * (head - 1.0) * r, at(b) + Vec3::Z * (head - 1.0) * r, r * head, q * head)
    })
    .collect();
    // how far a point is from the skin; where limbs meet they flow into each other
    let far = |p: Vec3| {
        let p = p.with_x(p.x.abs());
        limbs.iter().fold(9.0f32, |all, (a, b, r, q)| {
            let l = *b - *a;
            let t = if l == Vec3::ZERO { 0.0 } else { ((p - *a).dot(l) / l.length_squared()).clamp(0.0, 1.0) };
            let d = p.distance(*a + l * t) - (r + (q - r) * t);
            let soft = 0.045;
            let h = (soft - (all - d).abs()).max(0.0) / soft;
            all.min(d) - h * h * soft / 4.0
        })
    };
    let (a, e) = (around.to_radians(), above.to_radians());
    let to = vec3(a.sin() * e.cos(), -a.cos() * e.cos(), e.sin());
    let right = vec3(a.cos(), a.sin(), 0.0);
    let up = to.cross(right);
    let (mut lo, mut hi) = (Vec2::MAX, Vec2::MIN);
    for (p, r) in limbs.iter().flat_map(|l| [(l.0, l.2), (l.1, l.3)]).flat_map(|(p, r)| [(p, r), (p * vec3(-1.0, 1.0, 1.0), r)]) {
        let q = vec2(p.dot(right), p.dot(up));
        (lo, hi) = (lo.min(q - r), hi.max(q + r));
    }
    let (middle, scale) = ((lo + hi) * 0.5, (hi - lo).max_element() / 0.86);
    let light = (to - right * 0.5 + Vec3::Z * 0.9).normalize();
    let row = |y: u32| -> Vec<u8> {
        (0..size)
            .flat_map(|x| {
                let q = (vec2(x as f32 + 0.5, size as f32 - y as f32 - 0.5) / size as f32 - 0.5) * scale + middle;
                let start = right * q.x + up * q.y + to * 3.0;
                let mut t = 0.0;
                for _ in 0..60 {
                    let d = far(start - to * t);
                    t += d;
                    if d < 5e-4 || t > 6.0 {
                        break;
                    }
                }
                if t > 5.9 {
                    return [255; 4];
                }
                let p = start - to * t;
                let n = [Vec3::X, Vec3::Y, Vec3::Z].map(|h| far(p + h * 1e-3) - far(p - h * 1e-3));
                let v = tint * (0.52 + 0.52 * Vec3::from_array(n).normalize_or_zero().dot(light).max(0.0));
                [v.x as u8, v.y as u8, v.z as u8, 255]
            })
            .collect()
    };
    let rows: Vec<Vec<u8>> = (0..size).into_par_iter().map(row).collect();
    RgbaImage::from_raw(size, size, rows.concat()).unwrap()
}

/// The widest gap between trunk and arm, in parts of the height.
const AIR: f32 = 0.05;
/// What keeps the first neutral view from being neutral, read from its outline; `None` when it is fine.
pub fn flaw(kind: Kind, view: &RgbaImage) -> Option<&'static str> {
    let (w, h) = view.dimensions();
    let on = |x: u32, y: u32| view.get_pixel(x, y)[3] > 128;
    let rows: Vec<u32> = (0..h).filter(|y| (0..w).any(|x| on(x, *y))).collect();
    let columns: Vec<u32> = (0..w).filter(|x| (0..h).any(|y| on(*x, y))).collect();
    let (top, bottom) = (*rows.first()?, *rows.last()?);
    let (left, right) = (*columns.first()?, *columns.last()?);
    let (tall, wide) = ((bottom - top + 1) as f32, (right - left + 1) as f32);
    // the row at a part of the height, from the ground
    let row = |k: f32| bottom - ((tall * k) as u32).min(bottom - top);
    match kind {
        Kind::Beast => {
            // from the side: the widest gap between the legs, up to a sixth of the height
            let (low, high) = (row(0.02), row(0.16));
            let (mut gap, mut most, mut after) = (0u32, 0u32, false);
            for x in left..=right {
                let free = (high..=low).all(|y| !on(x, y));
                // what lies outside of the legs is no gap
                gap = if free && after { gap + 1 } else { 0 };
                after |= !free;
                if !free { continue }
                if (x + 1..=right).any(|x| (high..=low).any(|y| on(x, y))) { most = most.max(gap) }
            }
            // a long foot on the ground belongs to a leg that sits
            let ground: Vec<u32> = (left..=right).filter(|x| (row(0.04)..=bottom).any(|y| on(*x, y))).collect();
            let mut runs = vec![];
            for x in ground {
                match runs.last_mut() {
                    Some((_, b)) if x - *b < (wide * 0.03) as u32 + 2 => *b = x,
                    _ => runs.push((x, x)),
                }
            }
            let long = runs.iter().map(|(a, b)| b - a + 1).max()? as f32;
            if (most as f32) < wide * 0.13 {
                Some("the hind feet are not under the hips")
            } else if long > wide * 0.36 {
                Some("a leg lies on the ground")
            } else {
                None
            }
        }
        Kind::Human => {
            // air between the trunk and each arm
            let mut air = [0usize; 2];
            let mut widest = [0u32; 2];
            let step = (tall / 200.0).max(1.0) as usize;
            for y in (row(0.75)..row(0.12)).step_by(step) {
                let mut runs: Vec<(u32, u32)> = vec![];
                for x in (left..=right).filter(|x| on(*x, y)) {
                    match runs.last_mut() {
                        Some((_, b)) if x - *b <= 1 + (wide * 0.008) as u32 => *b = x,
                        _ => runs.push((x, x)),
                    }
                }
                let middle = (left + right) / 2;
                let trunk = runs.iter().position(|(a, b)| a.saturating_sub(2) <= middle && middle <= b + 2);
                if let Some(t) = trunk {
                    for (k, gap) in [(0, (t > 0).then(|| runs[t].0 - runs[t - 1].1)), (1, runs.get(t + 1).map(|r| r.0 - runs[t].1))] {
                        air[k] += gap.is_some() as usize;
                        widest[k] = widest[k].max(gap.unwrap_or(0));
                    }
                }
            }
            let rows = ((row(0.12) - row(0.75)) as usize / step).max(1);
            if air.iter().any(|a| *a * 12 < rows) {
                Some("an arm touches the body")
            } else if widest.iter().any(|a| (*a as f32) < AIR * tall) {
                // the generator joins a sleeve to the body when it hangs beside it, and every raised arm pulls the body along
                Some("the arms hang close to the body")
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Skin between waist and knee of a figure that wears something there.
pub struct Bare {
    /// part of hips and thighs
    pub share: f32,
    pub skin: Vec3,
    /// where to look, in pixels: left, top, right, bottom
    area: [usize; 4],
    is: Vec<bool>,
}
/// The colour of the hands, Lab: of the lowest part of what is outermost on each side.
pub fn skin_of(view: &RgbaImage) -> Option<Vec3> {
    let (w, h) = (view.width() as usize, view.height() as usize);
    let on: Vec<bool> = view.pixels().map(|p| p[3] > 128).collect();
    let any = |y: usize| on[y * w..(y + 1) * w].iter().any(|m| *m);
    let (top, bottom) = ((0..h).find(|y| any(*y))?, (0..h).rev().find(|y| any(*y))?);
    let tall = bottom - top + 1;
    let row = |k: f32| bottom - (tall as f32 * k) as usize;
    let there = |x: &usize| (row(0.55)..row(0.15)).any(|y| on[y * w + x]);
    let (left, right) = ((0..w).find(there)?, (0..w).rev().find(there)?);
    let edge = (right - left) * 14 / 100;
    let mut hands = vec![];
    for side in [left..left + edge, right - edge..right + 1] {
        let rows: Vec<usize> = (row(0.62)..row(0.15)).rev().filter(|y| side.clone().filter(|x| on[y * w + x]).count() > 1).collect();
        let low = *rows.first()?;
        hands.extend(rows.into_iter().filter(|y| low - y < tall * 6 / 100).flat_map(|y| side.clone().map(move |x| y * w + x)).filter(|i| on[*i]).map(|i| { let p = view.as_raw(); genga_gen::likeness::lab(color::srgb8_to_linear([p[i * 4], p[i * 4 + 1], p[i * 4 + 2]]).into()) }));
    }
    let half = hands.len() / 2;
    Some(Vec3::from_array(std::array::from_fn(|k| { hands.sort_by(|a, b| a[k].total_cmp(&b[k])); hands[half][k] })))
}
/// Where a view has the colour of the skin.
pub fn is_skin(view: &RgbaImage, skin: Vec3) -> Vec<bool> {
    let own = vec2(skin.y, skin.z);
    view.par_pixels()
        .map(|p| {
            let c = genga_gen::likeness::lab(color::srgb8_to_linear([p[0], p[1], p[2]]).into());
            let hue = vec2(c.y, c.z);
            p[3] > 128 && (c.x - skin.x).abs() < 38.0 && hue.distance(own) < (own.length() * 0.45).max(14.0) && hue.angle_to(own).abs() < 0.35
        })
        .collect()
}
/// How bare the hips are, from the front or from behind. The skin has the colour of the hands, or it is known from
/// another view. `None` when there are no hands beside the body, or no clothes at all: fur, a robot.
pub fn bare(view: &RgbaImage, skin: Option<Vec3>) -> Option<Bare> {
    let (w, h) = (view.width() as usize, view.height() as usize);
    let on: Vec<bool> = view.pixels().map(|p| p[3] > 128).collect();
    let any = |y: usize| on[y * w..(y + 1) * w].iter().any(|m| *m);
    let (top, bottom) = ((0..h).find(|y| any(*y))?, (0..h).rev().find(|y| any(*y))?);
    let tall = bottom - top + 1;
    let row = |k: f32| bottom - (tall as f32 * k) as usize;
    let across = |a: usize, b: usize| -> Option<(usize, usize)> { let there = |x: &usize| (a..b).any(|y| on[y * w + x]); Some(((0..w).find(there)?, (0..w).rev().find(there)?)) };
    let (left, right) = across(row(0.55), row(0.15))?;
    let skin = match skin {
        Some(s) => s,
        None => skin_of(view)?,
    };
    let is = is_skin(view, skin);
    // clothes begin where the middle is no longer skin, and stays so
    let (middle, wide) = ((left + right) / 2, tall * 6 / 100);
    let (mut run, mut hip) = (0, None);
    for y in row(0.58)..row(0.22) {
        let (mut there, mut skin) = (0, 0);
        for i in y * w + middle.saturating_sub(wide)..y * w + (middle + wide).min(w) {
            there += on[i] as usize;
            skin += is[i] as usize;
        }
        run = if there > wide && skin * 5 < there * 2 { run + 1 } else { 0 };
        if run > tall * 4 / 100 {
            hip = Some(y + 1 - run);
            break;
        }
    }
    let hip = hip?;
    let (a, b) = across(row(0.25), row(0.15))?;
    let edge = (b - a) * 6 / 100;
    let from = hip + tall * 3 / 100;
    let area = [a.saturating_sub(edge), from, (b + edge).min(w - 1), (hip + tall / 5).min(row(0.22)).max(row(0.36)).max(from + 1)];
    let (mut all, mut skins) = (0, 0);
    for y in area[1]..area[3] {
        for i in y * w + area[0]..=y * w + area[2] {
            all += on[i] as usize;
            skins += is[i] as usize;
        }
    }
    Some(Bare { share: skins as f32 / all.max(1) as f32, skin, area, is })
}
/// More skin than a gap in a costume.
pub const BARE: f32 = 0.1;
/// The view with shorts where the hips were bare: `painted` is the same view with them, and only what covers skin is
/// taken from there. `None` when it shows another pose or no shorts.
pub fn covered(view: &RgbaImage, painted: &RgbaImage, bare: &Bare) -> Option<RgbaImage> {
    if view.dimensions() != painted.dimensions() || self::bare(painted, Some(bare.skin)).is_none_or(|b| b.share > BARE * 0.6) {
        return None;
    }
    let (mut both, mut any) = (0, 0);
    view.pixels().zip(painted.pixels()).for_each(|(a, b)| { both += (a[3] > 128 && b[3] > 128) as usize; any += (a[3] > 128 || b[3] > 128) as usize });
    if both * 100 < any * 88 {
        return None;
    }
    let (w, h) = (view.width() as usize, view.height() as usize);
    let new = self::bare(painted, Some(bare.skin))?;
    let near = |x: usize, y: usize, r: usize| (y.saturating_sub(r)..(y + r + 1).min(h)).any(|v| (x.saturating_sub(r)..(x + r + 1).min(w)).any(|u| bare.is[v * w + u]));
    let mut out = view.clone();
    let [x0, y0, x1, y1] = bare.area;
    for y in y0..(y1 + h / 24).min(h) {
        for x in x0..=x1 {
            let p = painted.get_pixel(x as u32, y as u32);
            let free = view.get_pixel(x as u32, y as u32)[3] < 200;
            // shorts are a little wider than the leg
            if p[3] > 200 && !new.is[y * w + x] && near(x, y, if free { w / 60 } else { w / 340 }) {
                out.put_pixel(x as u32, y as u32, *p);
            }
        }
    }
    Some(out)
}
/// The hue of the shins and of the knees, without how bright they are.
fn legs_color(i: &RgbaImage, lo: Vec2, hi: Vec2) -> [Vec2; 2] {
    [0.08, 0.16].map(|from| {
        let row = |part: f32| (hi.y - (hi.y - lo.y) * part) as u32;
        let (mut sum, mut n) = (Vec3::ZERO, 0.0);
        for y in row(from + 0.08)..row(from).min(i.height()) {
            for p in (lo.x as u32..=hi.x as u32).map(|x| i.get_pixel(x, y)).filter(|p| p[3] > 200) {
                sum += vec3(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0;
                n += 1.0;
            }
        }
        let l = genga_gen::likeness::lab((sum / f32::max(n, 1.0)).powf(2.2));
        vec2(l.y, l.z)
    })
}
/// Does another view show the same body in the same pose? `first` is the side view of an animal, or the front.
/// `None` when it does.
pub fn differs(kind: Kind, first: &RgbaImage, view: &RgbaImage, back: bool) -> Option<&'static str> {
    let shape = |i: &RgbaImage| -> Option<(Vec<Vec2>, Vec2, Vec2)> {
        let on: Vec<Vec2> = i.enumerate_pixels().filter(|(x, y, p)| p[3] > 128 && x % 2 == 0 && y % 2 == 0).map(|(x, y, _)| vec2(x as f32, y as f32)).collect();
        let (lo, hi) = on.iter().fold((Vec2::MAX, Vec2::MIN), |b, p| (b.0.min(*p), b.1.max(*p)));
        (!on.is_empty()).then_some((on, lo, hi))
    };
    let (on, lo, hi) = shape(view)?;
    let size = (hi - lo).max(Vec2::ONE);
    if kind == Kind::Human {
        // trousers, boots and shin guards go round the leg
        let (_, a, b) = shape(first)?;
        let (a, b) = (legs_color(first, a, b), legs_color(view, lo, hi));
        if a.iter().zip(&b).any(|(a, b)| a.distance(*b) > 22.0) {
            return Some("the legs have other colours than in front");
        }
    }
    if back {
        // from behind both sides are alike: a second tail or a turned body is not
        let there = |p: Vec2| p.x >= 0.0 && p.x < view.width() as f32 && view.get_pixel(p.x as u32, p.y as u32)[3] > 128;
        let alone = (-12..=12)
            .map(|k| {
                let twice = lo.x + hi.x + size.x * k as f32 * 0.02;
                on.iter().filter(|p| !there(vec2(twice - p.x, p.y))).count()
            })
            .min()?;
        return (alone as f32 > on.len() as f32 * 0.15).then_some("the two sides of the back view are not alike");
    }
    if kind != Kind::Beast {
        return None;
    }
    // the tail ends far from the head, which is the highest: how high above the ground?
    let tip = |on: &[Vec2], lo: Vec2, hi: Vec2| {
        let size = (hi - lo).max(Vec2::ONE);
        let mean = |f: &dyn Fn(&Vec2) -> bool, of: fn(&Vec2) -> f32| { let v: Vec<f32> = on.iter().filter(|p| f(p)).map(of).collect(); v.iter().sum::<f32>() / v.len().max(1) as f32 };
        let head = mean(&|p| p.y < lo.y + size.y * 0.02, |p| p.x);
        let left = head > (lo.x + hi.x) * 0.5;
        let y = mean(&|p| if left { p.x < lo.x + size.x * 0.03 } else { p.x > hi.x - size.x * 0.03 }, |p| p.y);
        (hi.y - y) / size.y
    };
    let (a, b, c) = shape(first)?;
    ((tip(&a, b, c) - tip(&on, lo, hi)).abs() > 0.22).then_some("the tail is in another place than in the side view")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(kind: Kind, around: f32, legs: f32) -> RgbaImage {
        let mut i = picture(kind, around, 0.0, legs, Vec3::splat(180.0), 512);
        i.pixels_mut().for_each(|p| p[3] = if p[0] == 255 { 0 } else { 255 });
        i
    }
    #[test]
    fn bodies_stand_as_they_should() {
        assert_eq!(flaw(Kind::Beast, &cut(Kind::Beast, 90.0, 0.47)), None);
        assert_eq!(flaw(Kind::Human, &cut(Kind::Human, 0.0, 0.47)), None);
        // from the side an arm lies on the body, and the legs of an animal seen from the front hide each other
        assert!(flaw(Kind::Human, &cut(Kind::Human, 90.0, 0.47)).is_some());
        assert!(flaw(Kind::Beast, &cut(Kind::Human, 90.0, 0.47)).is_some());
        // trunk and arms as three bars: a sleeve that hangs beside the body grows on to it
        let bars = |gap: i32| RgbaImage::from_fn(300, 400, |x, y| {
            let (x, y) = ((x as i32 - 150).abs(), y as i32);
            let on = x < 50 && (10..200).contains(&y) || (50 + gap..80 + gap).contains(&x) && (60..220).contains(&y) || x < 80 + gap && (40..60).contains(&y) || (10..45).contains(&x) && (190..390).contains(&y);
            image::Rgba([90, 90, 90, on as u8 * 255])
        });
        assert_eq!([6, 30].map(|gap| flaw(Kind::Human, &bars(gap))), [Some("the arms hang close to the body"), None]);
        // from behind it is even; seen at an angle it is not, and neither is one with something at its side
        let (side, back) = (cut(Kind::Beast, 90.0, 0.47), cut(Kind::Beast, 180.0, 0.47));
        assert_eq!(differs(Kind::Beast, &side, &back, true), None);
        assert!(differs(Kind::Beast, &side, &side, true).is_some());
        assert_eq!(differs(Kind::Beast, &side, &cut(Kind::Beast, 60.0, 0.47), false), None);
        // the cut for the head shows all of a large one: with short legs the plain body is one third head
        for legs in [0.2, 0.47] {
            let whole = cut(Kind::Human, 0.0, legs);
            let (h, [left, top, side]) = (genga_gen::faces::head(&whole).unwrap(), head_box(&whole).map(|x| x / 512.0));
            assert!(h.lo.x > left && h.hi.x < left + side && h.lo.y > top && h.hi.y < top + side * 0.9, "{legs}: {h:?} in {left} {top} {side}");
        }
        for want in [0.2, 0.3, 0.45] {
            let have = legs(&cut(Kind::Human, 0.0, want));
            assert!((have - want).abs() < 0.08, "{want}: {have}");
        }
        if let Ok(to) = std::env::var("GENGA_SHOTS") {
            for (n, k, a) in [("human", Kind::Human, 0.0), ("beast", Kind::Beast, 90.0), ("bird", Kind::Bird, 0.0)] {
                picture(k, a, 0.0, 0.2, vec3(228.0, 112.0, 62.0), 512).save(format!("{to}/body_{n}.png")).unwrap();
            }
        }
    }    /// A green figure: `cloth` below the waist is a loincloth, shorts or nothing.
    fn dressed(cloth: &str, back: bool) -> RgbaImage {
        let body = cut(Kind::Human, 0.0, 0.47);
        let (lo, hi) = body.enumerate_pixels().filter(|p| p.2[3] > 128).fold((512, 0), |b, p| (b.0.min(p.1), b.1.max(p.1)));
        RgbaImage::from_fn(512, 512, |x, y| {
            let p = body.get_pixel(x, y);
            let up = (hi - y.min(hi)) as f32 / (hi - lo) as f32;
            let side = (x as f32 - 256.0).abs();
            let c = match cloth {
                "loincloth" if (0.3..0.52).contains(&up) && side < if back { 0.0 } else { 16.0 } || (0.49..0.54).contains(&up) && side < 60.0 => [110, 50, 30],
                "shorts" if (0.28..0.54).contains(&up) && side < 60.0 => [60, 40, 30],
                _ => [110, 150, 50],
            };
            image::Rgba([c[0], c[1], c[2], p[3]])
        })
    }
    #[test]
    fn bare_hips_are_covered() {
        let (front, shorts) = (dressed("loincloth", false), dressed("shorts", false));
        let b = bare(&front, None).unwrap();
        assert!(b.share > 0.2, "{}", b.share);
        assert!(bare(&shorts, None).unwrap().share < 0.05 && bare(&dressed("", false), None).is_none());
        // the loincloth stays, the skin beside it goes
        let now = covered(&front, &shorts, &b).unwrap();
        let left = bare(&now, Some(b.skin)).unwrap().share;
        assert!(left < 0.05, "{left}");
        assert!(now.pixels().filter(|p| p.0 == [110, 50, 30, 255]).count() * 10 > front.pixels().filter(|p| p.0 == [110, 50, 30, 255]).count() * 8);
        assert!(covered(&front, &front, &b).is_none() && covered(&front, &cut(Kind::Human, 90.0, 0.47), &b).is_none());
        // from behind there is only the belt
        assert!(bare(&dressed("loincloth", true), Some(b.skin)).unwrap().share > 0.5);
    }
}
