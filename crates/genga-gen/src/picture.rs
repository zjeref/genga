//! Pictures as input: read them the right way up, cut the subject out, centre it, and say in plain
//! words what will go wrong.

use crate::*;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage, imageops};
use rayon::prelude::*;
use std::{collections::VecDeque, path::Path};

/// Side of a prepared picture.
pub const SIZE: u32 = 1024;
/// Part of the side that the subject fills.
const FILL: f32 = 0.92;

pub fn read(path: &Path) -> Result<RgbaImage> {
    let bytes = std::fs::read(path).map_err(|e| Error::io(path, e))?;
    decode(&bytes).map_err(|e| Error::invalid(format!("{} is not a picture that can be read ({e}); use PNG, JPEG or WebP", path.display())))
}
pub fn decode(bytes: &[u8]) -> std::result::Result<RgbaImage, image::ImageError> {
    let mut r = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(1 << 30);
    r.limits(limits);
    let mut d = r.into_decoder()?;
    // phones store the picture lying and a note which way is up
    let turn = d.orientation()?;
    let mut i = DynamicImage::from_decoder(d)?;
    i.apply_orientation(turn);
    Ok(i.to_rgba8())
}
/// Somebody has cut the subject out already.
pub fn has_cutout(i: &RgbaImage) -> bool {
    let clear = i.pixels().filter(|p| p[3] < 128).count();
    let solid = i.pixels().filter(|p| p[3] > 200).count();
    let all = (i.width() * i.height()) as usize;
    clear * 50 > all && solid * 200 > all
}

/// A plain background that is taken away by arithmetic alone.
pub struct Key {
    pub name: &'static str,
    pub color: [u8; 3],
    /// the painter makes it paler; this much of it is left
    left: f32,
}
const KEYS: [Key; 3] = [Key { name: "magenta", color: [255, 0, 255], left: 170.0 }, Key { name: "green", color: [0, 200, 0], left: 100.0 }, Key { name: "blue", color: [0, 70, 255], left: 80.0 }];
impl Key {
    /// How much more of this colour than of the others.
    fn excess(&self, p: [f32; 3]) -> f32 {
        match self.name {
            "magenta" => p[0].min(p[2]) - p[1],
            "green" => p[1] - p[0].max(p[2]),
            _ => p[2] - p[0].max(p[1]),
        }
    }
    /// A colour without what the background lent it.
    fn clean(&self, mut p: [f32; 3]) -> [f32; 3] {
        let e = self.excess(p).max(0.0);
        match self.name {
            "magenta" => { p[0] -= e; p[2] -= e; }
            "green" => p[1] -= e,
            _ => p[2] -= e,
        }
        p
    }
    /// The one that a subject has least of.
    pub fn of(cut: &RgbaImage) -> &'static Key {
        let most = |k: &Key| {
            let mut e: Vec<f32> = cut.pixels().filter(|p| p[3] > 200).step_by(7).map(|p| k.excess([p[0] as f32, p[1] as f32, p[2] as f32]).max(0.0) / k.left).collect();
            let n = e.len() * 99 / 100;
            if e.is_empty() { 0.0 } else { *e.select_nth_unstable_by(n, f32::total_cmp).1 }
        };
        let all = KEYS.each_ref().map(most);
        // the first ones stand out more, so a little of their colour does no harm
        KEYS.iter().zip(all).find(|(_, m)| *m < 0.12).or_else(|| KEYS.iter().zip(all).min_by(|a, b| a.1.total_cmp(&b.1))).unwrap().0
    }
}
/// A cut-out on one colour.
pub fn on(i: &RgbaImage, color: [u8; 3]) -> RgbaImage {
    let mut o = i.clone();
    o.pixels_mut().for_each(|p| { let a = p[3] as f32 / 255.0; p.0 = [0, 1, 2, 3].map(|c| if c == 3 { 255 } else { (p[c] as f32 * a + color[c] as f32 * (1.0 - a)).round() as u8 }) });
    o
}
/// The subject of a picture that has one of the [`KEYS`] all around it, with soft edges and without a rim in that
/// colour. `None` when the background is anything else.
pub fn unkey(i: &RgbaImage) -> Option<RgbaImage> {
    let (w, h) = (i.width() as usize, i.height() as usize);
    let rim = (w.min(h) / 50).max(2);
    let mut edge: Vec<[u8; 3]> = i.enumerate_pixels().filter(|(x, y, _)| { let (x, y) = (*x as usize, *y as usize); x < rim || y < rim || x + rim >= w || y + rim >= h }).map(|(_, _, p)| [p[0], p[1], p[2]]).collect();
    let n = edge.len();
    let back = [0, 1, 2].map(|c| { edge.sort_unstable_by_key(|p| p[c]); edge[n / 2][c] as f32 });
    let near = edge.iter().filter(|p| (0..3).all(|c| (p[c] as f32 - back[c]).abs() < 26.0)).count();
    let key = KEYS.iter().max_by(|a, b| a.excess(back).total_cmp(&b.excess(back)))?;
    let full = key.excess(back);
    if near * 10 < n * 9 || full < 45.0 {
        return None;
    }
    let color = |k: usize| { let p = i.get_pixel((k % w) as u32, (k / w) as u32); [p[0] as f32, p[1] as f32, p[2] as f32] };
    let a: Vec<f32> = (0..w * h).into_par_iter().map(|k| (1.0 - key.excess(color(k)) / full).clamp(0.0, 1.0)).collect();
    // how many solid pixels are around each one
    let around = |r: usize| {
        let mut sum = vec![0u32; (w + 1) * (h + 1)];
        for y in 0..h {
            for x in 0..w {
                sum[(y + 1) * (w + 1) + x + 1] = (a[y * w + x] > 0.5) as u32 + sum[y * (w + 1) + x + 1] + sum[(y + 1) * (w + 1) + x] - sum[y * (w + 1) + x];
            }
        }
        (0..w * h).map(|k| {
            let (x, y) = (k % w, k / w);
            let (x0, y0, x1, y1) = (x.saturating_sub(r), y.saturating_sub(r), (x + r + 1).min(w), (y + r + 1).min(h));
            (sum[y1 * (w + 1) + x1] + sum[y0 * (w + 1) + x0] - sum[y0 * (w + 1) + x1] - sum[y1 * (w + 1) + x0]) as f32 / ((x1 - x0) * (y1 - y0)) as f32
        }).collect::<Vec<f32>>()
    };
    let (close, wide) = (around(2), around(5));
    let mut out = RgbaImage::new(w as u32, h as u32);
    out.pixels_mut().enumerate().for_each(|(k, o)| {
        let c = color(k);
        // inside nothing shines through, and far from the subject there is only its shadow
        let soft = if wide[k] > 0.999 { 1.0 } else if close[k] == 0.0 { 0.0 } else { ((a[k] - 0.1) / 0.75).clamp(0.0, 1.0) };
        // metal mirrors the background, so its colour goes from the inside as well
        let c = key.clean(if wide[k] > 0.999 { c } else { let a = a[k].max(0.2); [0, 1, 2].map(|m| ((c[m] - back[m] * (1.0 - a)) / a).clamp(0.0, 255.0)) });
        o.0 = [c[0].round() as u8, c[1].round() as u8, c[2].round() as u8, (soft * 255.0).round() as u8];
    });
    has_cutout(&out).then_some(out)
}

/// A separate region of the subject.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    /// left, top, right, bottom as parts of the picture, 0 to 1
    pub bounds: [f32; 4],
    /// part of the picture it covers
    pub area: f32,
}
/// How many separate things a cut-out shows; dust does not count.
pub fn things(cut: &RgbaImage) -> usize {
    let all = regions(cut);
    all.iter().filter(|r| r.area > all[0].area * 0.01).count().max(1)
}
/// A picture ready for the generator.
#[derive(Clone, Debug)]
pub struct Prepared {
    /// `SIZE` square, transparent around the subject
    pub picture: RgbaImage,
    /// place of the prepared square in the source: left, top and side in source pixels
    pub frame: [f32; 3],
    /// separate things, biggest first
    pub regions: Vec<Region>,
    /// what will go wrong, in plain words
    pub warnings: Vec<String>,
}

/// Regions of the mask, biggest first. Specks below a thousandth of the picture do not count.
pub fn regions(i: &RgbaImage) -> Vec<Region> {
    // a small copy is enough and ignores hair-thin gaps
    let k = 320.0 / i.width().max(i.height()) as f32;
    let (w, h) = (((i.width() as f32 * k) as u32).max(1), ((i.height() as f32 * k) as u32).max(1));
    let small = imageops::resize(i, w, h, imageops::FilterType::Triangle);
    let on: Vec<bool> = small.pixels().map(|p| p[3] > 90).collect();
    let mut seen = vec![false; on.len()];
    let mut out = vec![];
    for start in 0..on.len() {
        if !on[start] || seen[start] {
            continue;
        }
        let (mut b, mut n, mut todo) = ([w, h, 0, 0], 0u32, VecDeque::from([start]));
        seen[start] = true;
        while let Some(p) = todo.pop_front() {
            let (x, y) = (p as u32 % w, p as u32 / w);
            n += 1;
            b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
            for (dx, dy) in [(-1i32, 0), (1, 0), (0, -1), (0, 1)] {
                let (a, c) = (x as i32 + dx, y as i32 + dy);
                if a >= 0 && c >= 0 && a < w as i32 && c < h as i32 {
                    let q = (c as u32 * w + a as u32) as usize;
                    if on[q] && !seen[q] {
                        seen[q] = true;
                        todo.push_back(q);
                    }
                }
            }
        }
        if n * 1000 > w * h {
            out.push(Region { bounds: [b[0] as f32 / w as f32, b[1] as f32 / h as f32, b[2] as f32 / w as f32, b[3] as f32 / h as f32], area: n as f32 / (w * h) as f32 });
        }
    }
    out.sort_by(|a, b| b.area.total_cmp(&a.area));
    out
}

/// Centre a subject that is cut out, and look for trouble. `within`: only this part of the picture
/// (as in [`Region::bounds`]).
pub fn prepare(cut: &RgbaImage, within: Option<[f32; 4]>) -> Result<Prepared> {
    let (w, h) = (cut.width() as f32, cut.height() as f32);
    let mut cut = cut.clone();
    let area = within.map(|b| [b[0] * w, b[1] * h, b[2] * w, b[3] * h]);
    if let Some(a) = area {
        cut.enumerate_pixels_mut().filter(|(x, y, _)| { let (x, y) = (*x as f32, *y as f32); x < a[0] || y < a[1] || x >= a[2] || y >= a[3] }).for_each(|(_, _, p)| p[3] = 0);
    }
    let found = regions(&cut);
    let Some(main) = found.first().copied() else {
        return Err(Error::invalid("no subject was found in the picture. Use one where a single thing stands out from the background, or cut it out yourself (PNG with a transparent background)"));
    };
    // small things beside the subject belong to it, dust does not
    let parts: Vec<Region> = found.iter().copied().filter(|r| r.area > main.area * 0.01).collect();
    let b = parts.iter().fold([1.0f32, 1.0, 0.0, 0.0], |b, r| [b[0].min(r.bounds[0]), b[1].min(r.bounds[1]), b[2].max(r.bounds[2]), b[3].max(r.bounds[3])]);
    let (x0, y0, x1, y1) = (b[0] * w, b[1] * h, b[2] * w, b[3] * h);
    let mut warnings = vec![];
    let long = (x1 - x0).max(y1 - y0);

    // a subject that runs out of the picture
    let mut cut_at = vec![];
    if within.is_none() {
        let on = |x: u32, y: u32| cut.get_pixel(x, y)[3] > 128;
        let (iw, ih) = (cut.width(), cut.height());
        let share = |n: usize, of: f32| n as f32 / of.max(1.0);
        let sides = [
            ("left", share((0..ih).filter(|y| on(0, *y)).count(), y1 - y0)),
            ("right", share((0..ih).filter(|y| on(iw - 1, *y)).count(), y1 - y0)),
            ("top", share((0..iw).filter(|x| on(*x, 0)).count(), x1 - x0)),
            ("bottom", share((0..iw).filter(|x| on(*x, ih - 1)).count(), x1 - x0)),
        ];
        cut_at.extend(sides.iter().filter(|s| s.1 > 0.06).map(|s| s.0));
    }
    if main.area > 0.93 && cut_at.len() > 2 {
        return Err(Error::invalid("the subject fills the whole picture, so there is no outline to work from. Use a picture that shows the whole thing with some background around it"));
    }
    if !cut_at.is_empty() {
        warnings.push(format!("the subject is cut off at the {} edge of the picture: the model ends there or gets an invented end. A picture that shows all of it gives a complete model", cut_at.join(" and the ")));
    }
    let big: Vec<&Region> = parts.iter().filter(|r| r.area > main.area * 0.2).collect();
    if big.len() > 1 {
        warnings.push(format!("there are {} separate things in the picture and they become one model; gen.scene makes one model of each", big.len()));
    }
    if long < 260.0 {
        warnings.push(format!("the subject is only {} pixels large, so details are guessed; 500 pixels or more give a better model", long.round()));
    }
    // the prepared square
    let side = long / FILL;
    let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    let frame = [cx - side * 0.5, cy - side * 0.5, side];
    let mut colors = (0f64, 0f64, 0f64);
    for p in cut.pixels().filter(|p| p[3] > 200) {
        let (hi, lo) = (p.0[..3].iter().max().unwrap(), p.0[..3].iter().min().unwrap());
        colors = (colors.0 + (*hi - *lo) as f64, colors.1 + *hi as f64, colors.2 + 1.0);
    }
    if colors.2 > 0.0 && colors.0 / colors.2 < 9.0 && colors.1 / colors.2 > 100.0 {
        warnings.push("the picture has nearly no colours (a drawing or a black and white photo?), so the model is grey as well; colour it with material.set, or colour the picture first".into());
    }
    Ok(Prepared { picture: square(&cut, frame), frame, regions: found, warnings })
}
/// Cut a square out of a picture ([`Prepared::frame`]) and bring it to `SIZE`; outside it is transparent.
pub fn square(i: &RgbaImage, [left, top, side]: [f32; 3]) -> RgbaImage {
    // shrink first, so that fine patterns do not flicker
    let k = SIZE as f32 / side;
    let (src, k) = if k < 0.8 {
        let (w, h) = ((i.width() as f32 * k).round().max(1.0) as u32, (i.height() as f32 * k).round().max(1.0) as u32);
        (soft(i, w, h), 1.0)
    } else {
        (i.clone(), k)
    };
    let scale = src.width() as f32 / i.width() as f32;
    let (l, t) = (left * scale, top * scale);
    RgbaImage::from_fn(SIZE, SIZE, |x, y| {
        let (u, v) = ((x as f32 + 0.5) / k + l - 0.5, (y as f32 + 0.5) / k + t - 0.5);
        sample(&src, u, v)
    })
}
/// The program that cuts out also moves: it gives a square around the subject. This brings the cut-out back to
/// where it was, with the colours of the picture itself. `None` when it is not found there.
pub fn in_place(picture: &RgbaImage, cut: &RgbaImage) -> Option<RgbaImage> {
    let (w, h, cw, ch) = (picture.width() as i32, picture.height() as i32, cut.width() as i32, cut.height() as i32);
    // the most telling places of each field of a grid: the strongest change of colour, and one on the outline,
    // without which a flat colour could slip
    let gray = |p: &image::Rgba<u8>| p[0] as i32 + p[1] as i32 + p[2] as i32;
    let at = |x: i32, y: i32| cut.get_pixel(x.clamp(0, cw - 1) as u32, y.clamp(0, ch - 1) as u32);
    let n = 9;
    let marks: Vec<(i32, i32, image::Rgba<u8>)> = (0..n * n)
        .flat_map(|k| {
            let (x0, y0) = (k % n * cw / n, k / n * ch / n);
            let solid = move |x: i32, y: i32| [(0, 0), (2, 0), (0, 2), (2, 2)].iter().all(|(a, b)| at(x + a, y + b)[3] == 255);
            let field = move |step: usize| (0..ch / n).step_by(step).flat_map(move |y| (0..cw / n).step_by(step).map(move |x| (x0 + x, y0 + y)));
            let inner = field(3).filter(|(x, y)| solid(*x, *y)).max_by_key(|(x, y)| { let g = |a: i32, b: i32| gray(at(x + a, y + b)); (g(2, 0) - g(0, 0)).abs() + (g(0, 2) - g(0, 0)).abs() });
            // as close to the outline as its softness allows
            let near = move |x: i32, y: i32| (1..5).find(|d| [(*d, 0), (-d, 0), (0, *d), (0, -d)].iter().any(|(a, b)| at(x + a, y + b)[3] < 40));
            let edge = field(1).filter(|(x, y)| at(*x, *y)[3] == 255).filter_map(|(x, y)| Some((near(x, y)?, x, y))).min().map(|e| (e.1, e.2));
            inner.into_iter().chain(edge).map(|(x, y)| (x, y, *at(x, y)))
        })
        .collect();
    if marks.len() < 4 {
        return None;
    }
    let most = 24 * marks.len() as u32;
    let (off, left, top) = (-ch / 2..=h - ch / 2)
        .into_par_iter()
        .filter_map(|top| {
            (-cw / 2..=w - cw / 2)
                .filter_map(|left| {
                    let mut off = 0u32;
                    for (x, y, c) in &marks {
                        let (x, y) = (x + left, y + top);
                        let p = if x >= 0 && y >= 0 && x < w && y < h { picture.get_pixel(x as u32, y as u32).0 } else { [0, 0, 0, 0] };
                        off += (0..3).map(|k| p[k].abs_diff(c[k]) as u32).sum::<u32>();
                        if off > most {
                            return None;
                        }
                    }
                    Some((off, left, top))
                })
                .min()
        })
        .min()?;
    log::debug!("cut-out found at {left}, {top}, {off} off");
    Some(RgbaImage::from_fn(picture.width(), picture.height(), |x, y| {
        let (a, b) = (x as i32 - left, y as i32 - top);
        let mut p = *picture.get_pixel(x, y);
        p[3] = if a >= 0 && b >= 0 && a < cw && b < ch { cut.get_pixel(a as u32, b as u32)[3] } else { 0 };
        p
    }))
}
/// Smaller copy with colours weighted by alpha, so that the old background does not shine through.
/// In 0..1: `imageops::resize` cuts off everything above 1.
fn soft(i: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let mut f = image::Rgba32FImage::new(i.width(), i.height());
    f.pixels_mut().zip(i.pixels()).for_each(|(f, p)| { let a = p[3] as f32 / 255.0; f.0 = [p[0] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[2] as f32 / 255.0 * a, a]; });
    let s = imageops::resize(&f, w, h, imageops::FilterType::Triangle);
    RgbaImage::from_fn(w, h, |x, y| {
        let p = s.get_pixel(x, y);
        let a = p[3].max(1e-4);
        let c = |k: usize| (p[k] / a * 255.0).round() as u8;
        image::Rgba([c(0), c(1), c(2), (p[3] * 255.0).round() as u8])
    })
}
/// Between four pixels, weighted by alpha.
pub(crate) fn sample(i: &RgbaImage, u: f32, v: f32) -> image::Rgba<u8> {
    let (x, y) = (u.floor(), v.floor());
    let (fx, fy) = (u - x, v - y);
    let mut s = [0f32; 4];
    for (dx, dy, k) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
        let (a, b) = (x as i64 + dx, y as i64 + dy);
        if a < 0 || b < 0 || a >= i.width() as i64 || b >= i.height() as i64 {
            continue;
        }
        let p = i.get_pixel(a as u32, b as u32);
        let w = k * p[3] as f32 / 255.0;
        (0..3).for_each(|c| s[c] += p[c] as f32 * w);
        s[3] += w;
    }
    if s[3] < 1e-4 {
        return image::Rgba([0; 4]);
    }
    image::Rgba([(s[0] / s[3]).round() as u8, (s[1] / s[3]).round() as u8, (s[2] / s[3]).round() as u8, (s[3] * 255.0).round() as u8])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(size: (u32, u32), boxes: &[[u32; 4]]) -> RgbaImage {
        RgbaImage::from_fn(size.0, size.1, |x, y| if boxes.iter().any(|b| x >= b[0] && y >= b[1] && x < b[2] && y < b[3]) { image::Rgba([200, 60, 20, 255]) } else { image::Rgba([0; 4]) })
    }
    #[test]
    fn centred_and_large() {
        let p = prepare(&with((1600, 900), &[[200, 300, 600, 700]]), None).unwrap();
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        let on: Vec<(u32, u32)> = p.picture.enumerate_pixels().filter(|p| p.2[3] > 128).map(|p| (p.0, p.1)).collect();
        let (x0, x1) = (on.iter().map(|p| p.0).min().unwrap(), on.iter().map(|p| p.0).max().unwrap());
        assert!(((x1 - x0) as f32 / SIZE as f32 - FILL).abs() < 0.02 && (x0 + x1).abs_diff(SIZE) < 12, "{x0} {x1}");
        assert_eq!(p.picture.get_pixel(512, 512).0, [200, 60, 20, 255]);
    }
    #[test]
    fn trouble_is_named() {
        let says = |i: &RgbaImage, w: &str| { let p = prepare(i, None).unwrap(); assert!(p.warnings.iter().any(|x| x.contains(w)), "{w}: {:?}", p.warnings) };
        says(&with((800, 800), &[[200, 300, 600, 800]]), "bottom edge");
        says(&with((800, 800), &[[100, 300, 300, 600], [500, 300, 700, 600]]), "2 separate things");
        says(&with((800, 800), &[[300, 300, 380, 420]]), "only 120 pixels");
        assert!(prepare(&with((800, 800), &[]), None).unwrap_err().to_string().contains("no subject"));
        assert!(prepare(&with((800, 800), &[[0, 0, 800, 800]]), None).unwrap_err().to_string().contains("whole picture"));
        // one of two
        let two = with((800, 800), &[[100, 300, 300, 600], [500, 300, 700, 600]]);
        let r = regions(&two);
        assert_eq!(r.len(), 2);
        assert!(prepare(&two, Some(r[1].bounds)).unwrap().warnings.is_empty());
    }
    /// Also one of a single colour, where only the outline tells the place.
    #[test]
    fn a_plain_background_is_taken_away() {
        // a grey and a white half with soft edges, on what the painter makes of each colour, with a shadow below
        let subject = RgbaImage::from_fn(300, 300, |x, y| {
            let far = (x as f32 - 150.0).hypot(y as f32 - 130.0);
            let c = if x < 150 { 120 } else { 245 };
            image::Rgba([c, c, c, ((100.5 - far).clamp(0.0, 1.0) * 255.0) as u8])
        });
        assert_eq!(Key::of(&subject).name, "magenta");
        assert_eq!(Key::of(&RgbaImage::from_pixel(9, 9, image::Rgba([230, 60, 200, 255]))).name, "green");
        for back in [[245, 62, 239], [60, 190, 70], [92, 156, 241]] {
            let mut p = on(&subject, back);
            for (x, y, c) in p.enumerate_pixels_mut() {
                if (100..200).contains(&x) && (245..260).contains(&y) {
                    (0..3).for_each(|k| c[k] = (c[k] as f32 * 0.8) as u8);
                }
            }
            let cut = unkey(&p).unwrap();
            let off = cut.pixels().zip(subject.pixels()).map(|(a, b)| a[3].abs_diff(b[3]) as u32).max().unwrap();
            assert!(off < 70, "{back:?}: {off}");
            assert!(cut.get_pixel(150, 252)[3] == 0, "the shadow stays");
            let tint = cut.pixels().zip(subject.pixels()).filter(|(a, _)| a[3] > 60).map(|(a, b)| (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap()).max().unwrap();
            assert!(tint < 40, "{back:?}: {tint}");
        }
        // white, or half of something else, is no such background
        assert!(unkey(&on(&subject, [255; 3])).is_none());
        let mut p = on(&subject, [245, 62, 239]);
        p.enumerate_pixels_mut().filter(|p| p.1 > 200).for_each(|p| p.2.0 = [90, 120, 60, 255]);
        assert!(unkey(&p).is_none());
    }
    #[test]
    fn a_large_subject_keeps_its_colours() {
        // 1800 pixels: it is made smaller first
        let i = RgbaImage::from_fn(2400, 2000, |x, y| {
            let inside = (300..2100).contains(&x) && (200..1800).contains(&y);
            image::Rgba(if !inside { [0, 255, 0, 0] } else if x < 1200 { [200, 120, 40, 255] } else { [30, 60, 220, 255] })
        });
        let p = prepare(&i, None).unwrap().picture;
        let near = |x: u32, c: [u8; 3]| (0..3).all(|k| p.get_pixel(x, SIZE / 2)[k].abs_diff(c[k]) < 3);
        assert!(near(300, [200, 120, 40]) && near(720, [30, 60, 220]), "{:?} {:?}", p.get_pixel(300, 512), p.get_pixel(720, 512));
        // nothing of the green behind it at the edge
        assert!(p.pixels().filter(|p| p[3] > 20).all(|p| p[1] < 130));
    }
    #[test]
    fn a_cutout_goes_back_to_its_place() {
        let mut photo = with((400, 300), &[[150, 90, 230, 210], [230, 150, 260, 170]]);
        photo.pixels_mut().filter(|p| p[3] == 0).for_each(|p| p.0 = [230, 230, 230, 255]);
        let cut = with((160, 160), &[[25, 20, 105, 140], [105, 80, 135, 100]]);
        let back = in_place(&photo, &cut).unwrap();
        assert!(back.enumerate_pixels().all(|(x, y, p)| (p[3] == 255) == (photo.get_pixel(x, y)[0] == 200)));
        assert!(in_place(&with((400, 300), &[]), &cut).is_none());
    }
}
