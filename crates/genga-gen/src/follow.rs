//! The movement of a scene, drawn by a model that invents nothing about it. The scene gives a guide
//! ([`Shot`], a folder made by `film.guides`): how far everything is, its ink lines, where the figures are,
//! and the place without them, for every picture. A painter gives a few key pictures. The model
//! ([`crate::engine::guided`]) then only draws the figures, in a window that moves along with them, so
//! they are drawn large; [`Piece::lay`] puts them back on the place, which therefore never flickers.

use crate::{picture::read, *};
use image::{GrayImage, RgbImage};
use genga_core::glam::{Mat4, Vec2, Vec3, Vec4, vec2, vec4};
use rayon::prelude::*;
use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
    io::Write,
    path::{Path, PathBuf},
};

/// How often the model sees each drawing, when nothing else is asked for. It packs four pictures into one,
/// so with 4 every drawing has a pack for itself and stays sharp however far the figure moves; with 1
/// four drawings share a pack: four times as quick, but what moves far smears.
pub const REPEAT: usize = 4;
/// The call that makes a guide.
pub const MAKE: &str = "film.guides {\"shot\": \"...\", \"path\": \"guides/shot1\", \"width\": 1664, \"fps\": 24}";
/// Drawn films have about this many drawings a second.
const DRAWINGS: f32 = 12.0;
/// The model packs four pictures into one, after the first.
const PACK: usize = 4;
/// Packs, after the first, in a piece that is drawn at once.
const PIECE: usize = 6;
/// The same between two painted keys: they hold the figure, and one longer run is better than two of which
/// the second only knows a drawing of the first.
const LONG: usize = 8;
/// Drawn pieces that are kept, about 15 MB each.
const KEPT: usize = 60;
/// Free space around the figures in the window, how far the model may draw beyond them (pixels of a
/// picture 1664 wide), and how much larger than in the picture they are drawn at most.
const MARGIN: f32 = 56.0;
const GROW: f32 = 28.0;
const ZOOM: f32 = 1.6;
const WIDE: f32 = 1664.0;
/// What a shadow takes from red, green and blue: it is cooler than the light.
const SHADE: [f32; 3] = [0.42, 0.40, 0.30];

#[derive(Clone, Copy, Debug)]
struct Camera {
    right: Vec3,
    up: Vec3,
    ahead: Vec3,
    half: Vec2,
    at: Vec3,
}
impl Camera {
    /// Where a point of the scene is seen, in parts of the picture.
    fn sees(&self, p: Vec3) -> Option<Vec2> {
        let v = p - self.at;
        let z = v.dot(self.ahead);
        (z > 0.05).then(|| vec2(v.dot(self.right) / z / self.half.x * 0.5 + 0.5, 0.5 - v.dot(self.up) / z / self.half.y * 0.5))
    }
    fn read(v: &serde_json::Value) -> Option<Camera> {
        let v3 = |k: &str| { let a = v[k].as_array()?; Some(Vec3::from_array([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32, a.get(2)?.as_f64()? as f32])) };
        Some(Camera { right: v3("right")?, up: v3("up")?, ahead: v3("direction")?, half: vec2(v["half_width_over_distance"].as_f64()? as f32, v["half_height_over_distance"].as_f64()? as f32), at: v3("position").unwrap_or_default() })
    }
    /// Where a place of this picture (0..1, from the top left) is in the picture of another camera that
    /// stands at about the same spot.
    fn carry(&self, p: Vec2, to: &Camera) -> Option<Vec2> {
        let d = self.ahead + self.right * ((p.x * 2.0 - 1.0) * self.half.x) + self.up * ((1.0 - p.y * 2.0) * self.half.y);
        let z = d.dot(to.ahead);
        (z > 0.05).then(|| vec2(d.dot(to.right) / z / to.half.x * 0.5 + 0.5, 0.5 - d.dot(to.up) / z / to.half.y * 0.5))
    }
}

/// A guide folder: numbered pictures of one shot, the first is 1.
#[derive(Clone, Debug)]
pub struct Shot {
    pub dir: PathBuf,
    pub pictures: usize,
    pub fps: f32,
    /// of the guide pictures
    pub size: (u32, u32),
    /// names of pictures that are to be painted
    pub keys: Vec<(String, usize)>,
    place: PathBuf,
    /// instead of the folder: a few painted pictures of the place, which the camera turns over
    painted: Vec<(usize, RgbImage)>,
    masks: Vec<PathBuf>,
    shadows: Vec<PathBuf>,
    cameras: Vec<Camera>,
    /// for every picture: the points of the ground under everybody's hips
    stand: Vec<BTreeMap<String, Vec3>>,
    depth: PathBuf,
    lines: PathBuf,
}
/// Out of joints.json: under the hips, as low as somebody's lowest joint in the whole shot.
fn under_the_hips(text: &str) -> Option<Vec<BTreeMap<String, Vec3>>> {
    let v: Vec<serde_json::Value> = serde_json::from_str(text).ok()?;
    let point = |p: &serde_json::Value| Some(Vec3::from_array([p.get(0)?.as_f64()? as f32, p.get(1)?.as_f64()? as f32, p.get(2)?.as_f64()? as f32]));
    let mut floor: BTreeMap<String, f32> = BTreeMap::new();
    let mut all = vec![];
    for picture in &v {
        let mut here = BTreeMap::new();
        for (who, j) in picture["people"].as_object().into_iter().flatten() {
            let joints: Vec<Vec3> = j["neck_hips_head_arms_legs"].as_array().into_iter().flatten().filter_map(point).collect();
            let Some(hips) = joints.get(1) else { continue };
            let low = joints.iter().map(|p| p.z).fold(f32::INFINITY, f32::min);
            floor.entry(who.clone()).and_modify(|f| *f = f.min(low)).or_insert(low);
            here.insert(who.clone(), *hips);
        }
        all.push(here);
    }
    all.iter_mut().flatten().for_each(|(who, p)| p.z = floor[who]);
    Some(all)
}
fn file(dir: &Path, k: usize) -> PathBuf {
    dir.join(format!("{k:04}.png"))
}
impl Shot {
    /// `place`: a folder with the painted place for every picture, instead of the one in the guide.
    pub fn open(dir: &Path, place: Option<&Path>) -> Result<Shot> {
        let how = format!("make it with {MAKE}");
        let at = dir.join("frames.json");
        let text = std::fs::read_to_string(&at).map_err(|_| Error::invalid(format!("{} is no guide of a shot (there is no frames.json); {how}", dir.display())))?;
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| Error::invalid(format!("{} cannot be read ({e}); {how}", at.display())))?;
        let number = |v: &serde_json::Value| v.as_f64().filter(|x| *x > 0.0);
        let (Some(pictures), Some(fps), Some(w), Some(h)) = (number(&v["pictures"]), number(&v["fps"]), number(&v["size"][0]), number(&v["size"][1])) else {
            return Err(Error::invalid(format!("{} does not say how many pictures there are, how large and how fast; {how}", at.display())));
        };
        let mut below: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        below.sort();
        let named = |start: &str| below.iter().filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(start))).cloned().collect::<Vec<_>>();
        let cameras = std::fs::read_to_string(dir.join("camera.json")).ok().and_then(|t| serde_json::from_str::<Vec<serde_json::Value>>(&t).ok()).and_then(|l| l.iter().map(Camera::read).collect::<Option<Vec<_>>>()).unwrap_or_default();
        // without the 3D place, for a painted place that is another one
        let set = |name: &str| [name.to_string(), format!("figure_{name}")].into_iter().map(|n| dir.join(n)).find(|d| d.is_dir()).unwrap_or_default();
        let s = Shot {
            depth: set("depth"),
            lines: set("lines"),
            dir: dir.to_path_buf(),
            pictures: pictures as usize,
            fps: fps as f32,
            size: (w as u32, h as u32),
            keys: v["keys"].as_array().into_iter().flatten().filter_map(|k| Some((k["name"].as_str()?.to_string(), k["picture"].as_u64()? as usize))).collect(),
            place: place.map_or_else(|| dir.join("place"), Path::to_path_buf),
            painted: vec![],
            masks: named("mask"),
            shadows: named("shadow"),
            cameras,
            stand: std::fs::read_to_string(dir.join("joints.json")).ok().and_then(|t| under_the_hips(&t)).unwrap_or_default(),
        };
        if s.masks.is_empty() || !s.depth.is_dir() || !s.lines.is_dir() {
            return Err(Error::invalid(format!("the guide {} needs the sets \"depth\", \"lines\" and \"mask\"; {how}, without \"sets\" it makes all of them", dir.display())));
        }
        Ok(s)
    }
    /// Is everything there that pictures `first` to `last` need?
    pub fn check(&self, first: usize, last: usize) -> Result<()> {
        let place = self.painted.is_empty().then(|| (self.place.clone(), "place"));
        for (d, what) in [(self.depth.clone(), "depth"), (self.lines.clone(), "lines")].into_iter().chain(self.masks.iter().map(|m| (m.clone(), "mask"))).chain(place) {
            if let Some(k) = (first..=last).find(|k| !file(&d, *k).is_file()) {
                return Err(Error::invalid(format!("the {what} picture {} is missing; pictures {first} to {last} need {:04}.png to {:04}.png there", file(&d, k).display(), first, last)));
            }
        }
        Ok(())
    }
    /// Take the place of all pictures out of a few painted ones: a camera that only turns sees one painting,
    /// which slides by and never flickers. The first has the last word where two show the same. They must
    /// cover what is seen in pictures `first` to `last`.
    pub fn paint_place(&mut self, painted: Vec<(usize, RgbImage)>, (first, last): (usize, usize)) -> Result<()> {
        let each = "give a folder with the painted place for every picture instead (0001.png ...)";
        if self.cameras.len() < self.pictures {
            return Err(Error::invalid(format!("{} has no camera.json that fits, so the painted place cannot be turned with the camera; {}, or {each}", self.dir.display(), format_args!("make it again with {MAKE}"))));
        }
        let way = (first..=last).chain(painted.iter().map(|p| p.0)).map(|k| self.cameras[k - 1].at.distance(self.cameras[first - 1].at)).fold(0.0, f32::max);
        if way > 0.05 {
            return Err(Error::invalid(format!("the camera of this shot travels {way:.2} m; one painted picture of the place is enough only for a camera that turns on the spot. {each}")));
        }
        let open = |k: usize| (0..=16).flat_map(|y| (0..=16).map(move |x| vec2(x as f32, y as f32) / 16.0)).any(|p| !painted.iter().any(|(n, _)| self.cameras[k - 1].carry(p, &self.cameras[n - 1]).is_some_and(|q| inside(q) > -SPARE)));
        let bare: Vec<usize> = (first..=last).filter(|k| open(*k)).collect();
        if let Some(k) = bare.iter().max_by_key(|k| painted.iter().map(|p| p.0.abs_diff(**k)).min()) {
            return Err(Error::invalid(format!("the camera turns further than what is painted of the place: {} of {} pictures have a bare edge. Paint {} too and add it: \"place\": {{\"{}\": \"...\", \"{k}\": \"...\"}}", bare.len(), last + 1 - first, file(&self.dir.join("place"), *k).display(), painted.first().map_or(1, |p| p.0))));
        }
        self.painted = painted;
        Ok(())
    }
    /// The painted place as the camera sees it in picture `k`.
    fn turned(&self, k: usize, (w, h): (u32, u32)) -> RgbImage {
        let c = &self.cameras[k - 1];
        if let Some((_, i)) = self.painted.first().filter(|p| p.0 == k) {
            return fit(i, (w, h));
        }
        let mut out = vec![0u8; (w * h * 3) as usize];
        out.par_chunks_mut(w as usize * 3).enumerate().for_each(|(y, row)| {
            for x in 0..w as usize {
                let p = vec2((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                let (mut sum, mut left) = (Vec3::ZERO, 1.0);
                for (i, (n, pic)) in self.painted.iter().enumerate() {
                    let Some(q) = c.carry(p, &self.cameras[n - 1]) else { continue };
                    let far = inside(q);
                    if far < -SPARE {
                        continue;
                    }
                    // soft where the next painting goes on, but only if there is one
                    let goes_on = self.painted[i + 1..].iter().any(|(m, _)| c.carry(p, &self.cameras[m - 1]).is_some_and(|q| inside(q) > 0.0));
                    let f = left * if goes_on { (far / 0.03).clamp(0.0, 1.0) } else { 1.0 };
                    if f > 0.0 {
                        sum += smooth_at(pic, q) * f;
                        left -= f;
                    }
                }
                (0..3).for_each(|i| row[x * 3 + i] = sum[i].round().clamp(0.0, 255.0) as u8);
            }
        });
        RgbImage::from_raw(w, h, out).unwrap()
    }
    /// Pictures that show the same drawing, when nothing else is asked for.
    pub fn hold(&self) -> f32 {
        (self.fps / DRAWINGS).max(1.0)
    }
    /// Height that belongs to a width.
    pub fn height(&self, w: u32) -> u32 {
        ((w as f32 * self.size.1 as f32 / self.size.0 as f32 / 2.0).round() as u32 * 2).max(2)
    }
    /// Everything that moves, white.
    /// How much two drawings that follow each other differ (0 to 255), and how many times more than the scene
    /// moves between their pictures: that is about the same for all that one hand drew, and much more where one
    /// has other hands, folds or light.
    pub fn jump(&self, (a, one): (usize, &RgbImage), (b, two): (usize, &RgbImage)) -> Result<(f32, f32)> {
        let size = (416, 416 * one.height() / one.width());
        let depth = |k: usize| Ok::<_, Error>(fit(&image::DynamicImage::ImageRgba8(read(&file(&self.depth, k))?).to_rgb8(), size));
        let (one, two, m, n) = (fit(one, size), fit(two, size), self.figure(a, size)?, self.figure(b, size)?);
        let (from, to) = (depth(a)?, depth(b)?);
        let (mut drawn, mut moved, mut count) = (0u32, 0u32, 0u32);
        let far = |p: &image::Rgb<u8>, q: &image::Rgb<u8>| (0..3).map(|c| p[c].abs_diff(q[c]) as u32).sum::<u32>();
        for (x, y, p) in one.enumerate_pixels().filter(|p| m.get_pixel(p.0, p.1)[0] > 128 && n.get_pixel(p.0, p.1)[0] > 128) {
            drawn += far(p, two.get_pixel(x, y));
            moved += far(from.get_pixel(x, y), to.get_pixel(x, y));
            count += 3;
        }
        let (drawn, moved) = (drawn as f32 / count.max(1) as f32, moved as f32 / count.max(1) as f32);
        Ok((drawn, drawn / (moved + 0.5)))
    }
    fn figure(&self, k: usize, size: (u32, u32)) -> Result<GrayImage> {
        union(&self.masks, k, size)
    }
    /// How far the figures go in the picture, in pixels: as the ground under their hips, so that a held
    /// drawing neither jerks back with the place nor glides over it. Things without joints: as their middle.
    fn shift(&self, from: usize, to: usize, size: (u32, u32)) -> Result<Vec2> {
        if from == to {
            return Ok(Vec2::ZERO);
        }
        let s = vec2(size.0 as f32, size.1 as f32);
        let at = |k: usize, who: &String| self.cameras.get(k - 1)?.sees(*self.stand.get(k - 1)?.get(who)?);
        let ways: Vec<Vec2> = self.stand.get(from - 1).into_iter().flat_map(|m| m.keys()).filter_map(|w| Some((at(to, w)? - at(from, w)?) * s)).collect();
        if !ways.is_empty() {
            return Ok(ways.iter().sum::<Vec2>() / ways.len() as f32);
        }
        let (a, b) = (self.figure(from, size)?, self.figure(to, size)?);
        Ok(if bounds(&a).is_some() && bounds(&b).is_some() { middle(&b) - middle(&a) } else { Vec2::ZERO })
    }
    /// The place in picture `k`, with the shadow that the figures throw in picture `drawn`.
    fn place(&self, k: usize, drawn: usize, slide: Vec2, size: (u32, u32)) -> Result<RgbImage> {
        let mut p = if self.painted.is_empty() { fit(&image::DynamicImage::ImageRgba8(read(&file(&self.place, k))?).to_rgb8(), size) } else { self.turned(k, size) };
        let there: Vec<PathBuf> = self.shadows.iter().filter(|d| file(d, drawn).is_file()).cloned().collect();
        if !there.is_empty() {
            let s = moved(&union(&there, drawn, size)?, slide);
            let s = image::imageops::fast_blur(&s, 3.0 * size.0 as f32 / WIDE);
            for (p, s) in p.pixels_mut().zip(s.pixels()) {
                p.0 = std::array::from_fn(|c| (p[c] as f32 * (1.0 - s[0] as f32 / 255.0 * SHADE[c])).round() as u8);
            }
        }
        Ok(p)
    }
}
/// How far a picture may reach over the edge of the painting, in parts of its size: there the edge goes on.
const SPARE: f32 = 0.01;
/// Distance to the nearest edge of a picture whose sides are 1; outside it is negative.
fn inside(p: Vec2) -> f32 {
    p.min(Vec2::ONE - p).min_element()
}
/// The colour between the pixels, without making it soft (Catmull-Rom).
fn smooth_at(i: &RgbImage, p: Vec2) -> Vec3 {
    let p = p * vec2(i.width() as f32, i.height() as f32) - 0.5;
    let (b, f) = (p.floor(), p - p.floor());
    let weights = |t: f32| [((2.0 - t) * t - 1.0) * t * 0.5, ((3.0 * t - 5.0) * t * t + 2.0) * 0.5, ((4.0 - 3.0 * t) * t + 1.0) * t * 0.5, (t - 1.0) * t * t * 0.5];
    let (wx, wy) = (weights(f.x), weights(f.y));
    let at = |x: f32, y: f32| Vec3::from_array(i.get_pixel(x.clamp(0.0, i.width() as f32 - 1.0) as u32, y.clamp(0.0, i.height() as f32 - 1.0) as u32).0.map(|v| v as f32));
    (0..4).map(|y| (0..4).map(|x| at(b.x + x as f32 - 1.0, b.y + y as f32 - 1.0) * wx[x]).sum::<Vec3>() * wy[y]).sum()
}
fn union(dirs: &[PathBuf], k: usize, size: (u32, u32)) -> Result<GrayImage> {
    let mut all = GrayImage::new(size.0, size.1);
    for d in dirs {
        let i = image::DynamicImage::ImageRgba8(read(&file(d, k))?).to_luma8();
        let i = if i.dimensions() == size { i } else { resample::<1>(i.as_raw(), i.dimensions(), [0.0, 0.0, i.width() as f32, i.height() as f32], size).pipe(|v| GrayImage::from_raw(size.0, size.1, v).unwrap()) };
        all.pixels_mut().zip(i.pixels()).for_each(|(a, b)| a[0] = a[0].max(b[0]));
    }
    Ok(all)
}
trait Pipe: Sized {
    fn pipe<T>(self, f: impl FnOnce(Self) -> T) -> T {
        f(self)
    }
}
impl Pipe for Vec<u8> {}

/// Part of a picture in another size. `area` (left, top, right, bottom) may reach over the edge: there
/// the pixels at the edge go on.
fn resample<const C: usize>(src: &[u8], (sw, sh): (u32, u32), area: [f32; 4], (w, h): (u32, u32)) -> Vec<u8> {
    // Lanczos, widened when the picture gets smaller
    let weights = |from: f32, to: f32, n: u32, limit: u32| -> Vec<Vec<(usize, f32)>> {
        let step = (to - from) / n as f32;
        let wide = step.max(1.0);
        (0..n)
            .map(|i| {
                let c = from + (i as f32 + 0.5) * step - 0.5;
                let l = |x: f32| if x.abs() < 1e-4 { 1.0 } else if x.abs() >= 3.0 { 0.0 } else { let p = std::f32::consts::PI * x; 3.0 * p.sin() * (p / 3.0).sin() / (p * p) };
                let mut v: Vec<(usize, f32)> = ((c - 3.0 * wide).ceil() as i64..=(c + 3.0 * wide).floor() as i64).map(|k| (k.clamp(0, limit as i64 - 1) as usize, l((k as f32 - c) / wide))).collect();
                let sum: f32 = v.iter().map(|x| x.1).sum();
                v.iter_mut().for_each(|x| x.1 /= sum);
                v
            })
            .collect()
    };
    let (wx, wy) = (weights(area[0], area[2], w, sw), weights(area[1], area[3], h, sh));
    // only the rows that are needed
    let (lo, hi) = wy.iter().flatten().fold((usize::MAX, 0), |(a, b), x| (a.min(x.0), b.max(x.0)));
    let rows: Vec<Vec<[f32; C]>> = (lo..=hi)
        .into_par_iter()
        .map(|y| {
            let row = &src[y * sw as usize * C..][..sw as usize * C];
            wx.iter().map(|l| { let mut s = [0.0; C]; for (k, f) in l { for c in 0..C { s[c] += row[k * C + c] as f32 * f } } s }).collect()
        })
        .collect();
    let mut out = vec![0u8; w as usize * h as usize * C];
    out.par_chunks_mut(w as usize * C).zip(&wy).for_each(|(o, l)| {
        for x in 0..w as usize {
            for c in 0..C {
                o[x * C + c] = l.iter().map(|(k, f)| rows[k - lo][x][c] * f).sum::<f32>().round().clamp(0.0, 255.0) as u8;
            }
        }
    });
    out
}
fn cut(i: &RgbImage, area: [f32; 4], (w, h): (u32, u32)) -> RgbImage {
    RgbImage::from_raw(w, h, resample::<3>(i.as_raw(), i.dimensions(), area, (w, h))).unwrap()
}
fn fit(i: &RgbImage, size: (u32, u32)) -> RgbImage {
    if i.dimensions() == size { i.clone() } else { cut(i, [0.0, 0.0, i.width() as f32, i.height() as f32], size) }
}
fn moved(i: &GrayImage, d: Vec2) -> GrayImage {
    if d.length() < 0.02 {
        return i.clone();
    }
    let (w, h) = i.dimensions();
    GrayImage::from_raw(w, h, resample::<1>(i.as_raw(), (w, h), [-d.x, -d.y, w as f32 - d.x, h as f32 - d.y], (w, h))).unwrap()
}
/// The largest value within `r` pixels to each side.
fn grown(i: &GrayImage, r: usize) -> GrayImage {
    let pass = |src: &[u8], w: usize| -> Vec<u8> {
        // rows, and the result lies on its side
        let h = src.len() / w;
        let rows: Vec<Vec<u8>> = src.par_chunks(w).map(|row| (0..w).map(|x| *row[x.saturating_sub(r)..(x + r + 1).min(w)].iter().max().unwrap()).collect()).collect();
        let mut out = vec![0; src.len()];
        rows.iter().enumerate().for_each(|(y, row)| row.iter().enumerate().for_each(|(x, v)| out[x * h + y] = *v));
        out
    };
    let (w, h) = i.dimensions();
    GrayImage::from_raw(w, h, pass(&pass(i.as_raw(), w as usize), h as usize)).unwrap()
}
fn shrunk(i: &GrayImage, r: usize) -> GrayImage {
    let turn = |mut i: GrayImage| { i.pixels_mut().for_each(|p| p[0] = 255 - p[0]); i };
    turn(grown(&turn(i.clone()), r))
}
/// Without single specks: the middle one of 3 x 3.
fn quiet(i: &GrayImage) -> GrayImage {
    let (w, h) = (i.width() as usize, i.height() as usize);
    let src = i.as_raw();
    let mut out = src.clone();
    out.par_chunks_mut(w).enumerate().filter(|(y, _)| *y > 0 && y + 1 < h).for_each(|(y, row)| {
        for x in 1..w - 1 {
            let mut v: [u8; 9] = std::array::from_fn(|k| src[(y + k / 3 - 1) * w + x + k % 3 - 1]);
            row[x] = *v.select_nth_unstable(4).1;
        }
    });
    GrayImage::from_raw(w as u32, h as u32, out).unwrap()
}
fn bounds(m: &GrayImage) -> Option<[f32; 4]> {
    let mut b: Option<[u32; 4]> = None;
    for (x, y, _) in m.enumerate_pixels().filter(|p| p.2[0] > 60) {
        b = Some(b.map_or([x, y, x + 1, y + 1], |b| [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)]));
    }
    b.map(|b| b.map(|v| v as f32))
}
/// Where most of it is.
fn middle(m: &GrayImage) -> Vec2 {
    let (mut p, mut n) = (Vec2::ZERO, 0.0);
    for (x, y, v) in m.enumerate_pixels().filter(|p| p.2[0] > 60) {
        p += vec2(x as f32, y as f32) * v[0] as f32 / 255.0;
        n += v[0] as f32 / 255.0;
    }
    p / f32::max(n, 1.0)
}

/// The pictures that get a new drawing: the first, every painted key, and between them one about every
/// `hold` pictures. The last one is seen until `last`.
pub fn drawings(first: usize, last: usize, keys: &[usize], hold: f32) -> Result<Vec<usize>> {
    if !(1.0..=12.0).contains(&hold) {
        return Err(Error::invalid(format!("\"hold\" is {hold}; it is the number of pictures that show the same drawing, 1 to 12, usually 2 at 24 pictures a second")));
    }
    if first < 1 || last <= first {
        return Err(Error::invalid(format!("pictures {first} to {last} are no movement; \"last\" must be larger than \"first\"")));
    }
    let mut stops: Vec<usize> = keys.iter().copied().filter(|k| *k > first && *k <= last).collect();
    stops.sort();
    stops.dedup();
    let mut out = vec![first];
    for b in stops {
        let a = *out.last().unwrap();
        let n = (((b - a) as f32 / hold).round() as usize).max(1);
        out.extend((1..=n).map(|i| a + ((b - a) as f32 * i as f32 / n as f32).round() as usize));
    }
    // to the end without a key; what is left over belongs to the last drawing
    let a = *out.last().unwrap();
    out.extend((1..).map(|i| a + (i as f32 * hold).round() as usize).take_while(|k| *k <= last));
    out.dedup();
    if out.len() < 2 {
        return Err(Error::invalid(format!("pictures {first} to {last} would be a single drawing with \"hold\" {hold}; take more pictures or a smaller \"hold\"")));
    }
    Ok(out)
}
/// Cut the drawings into pieces that are drawn one after the other, at the painted keys where that is
/// possible. A piece that starts without a key goes on from the last drawing of the one before. Gives
/// the first and the last drawing of each, as places in `numbers`; the model sees every one `repeat` times.
pub fn pieces(numbers: &[usize], keys: &[usize], repeat: usize) -> Result<Vec<(usize, usize)>> {
    if ![1, 2, 4].contains(&repeat) {
        return Err(Error::invalid(format!("\"repeat\" is {repeat}; use 4 (every drawing stays sharp), 2 or 1 (four times as quick, for slow movement)")));
    }
    let most = PIECE * PACK / repeat;
    let long = longest(repeat) - 1;
    let n = numbers.len() - 1;
    let painted = |a: usize, b: usize| keys.iter().any(|k| (numbers[a]..=numbers[b]).contains(k));
    // the fewest that start without a key, then the fewest pieces, then all about as long
    let mut best: Vec<Option<([usize; 3], usize)>> = vec![Some(([0; 3], 0))];
    for b in 1..=n {
        let way = (b.saturating_sub(long)..b).filter(|a| (*a > 0 || painted(0, b)) && (b - a <= most || painted(*a, *a) && painted(b, b))).filter_map(|a| best[a].map(|([bare, runs, even], _)| ([bare + !painted(a, a) as usize, runs + 1, even + (b - a) * (b - a)], a))).min();
        best.push(way);
    }
    let mut out = vec![];
    let mut b = n;
    while b > 0 {
        let Some((_, a)) = best[b] else {
            return Err(Error::invalid(format!("nothing is painted between picture {} and {}, so the model does not know how the figure looks. Paint picture {} and give it in \"keys\"", numbers[0], numbers[n.min(most)], numbers[0])));
        };
        out.push((a, b));
        b = a;
    }
    out.reverse();
    Ok(out)
}

/// How many drawings the model makes in one run when it knows both ends.
pub fn longest(repeat: usize) -> usize {
    LONG * PACK / repeat + 1
}

/// The window around the figures for every drawing of a piece.
#[derive(Clone, Debug)]
pub struct Piece {
    /// the picture of the guide that each drawing shows
    pub numbers: Vec<usize>,
    pub repeat: usize,
    /// of the finished pictures
    pub full: (u32, u32),
    /// of the window, as the model draws it
    pub size: (u32, u32),
    /// for each drawing: left, top, right, bottom in the finished picture
    pub windows: Vec<[f32; 4]>,
}
impl Piece {
    /// `load`: how much the model can draw at once, see [`crate::engine::guided`].
    pub fn plan(shot: &Shot, numbers: &[usize], repeat: usize, full: (u32, u32), load: f32) -> Result<Piece> {
        let boxes: Vec<Option<[f32; 4]>> = numbers.par_iter().map(|k| shot.figure(*k, full).map(|m| bounds(&m))).collect::<Result<_>>()?;
        if boxes.iter().all(|b| b.is_none()) {
            return Err(Error::invalid(format!("nobody is seen in pictures {} to {}, so there is nothing to draw; check the folders mask* of the guide", numbers[0], numbers[numbers.len() - 1])));
        }
        // while nobody is seen the window stays where it was
        let near = |i: usize| (0..boxes.len()).filter_map(|k| boxes[k].map(|b| (k.abs_diff(i), b))).min_by_key(|x| x.0).unwrap().1;
        let boxes: Vec<[f32; 4]> = (0..boxes.len()).map(near).collect();
        let k = full.0 as f32 / WIDE;
        let area = load * 256.0 / (((numbers.len() - 1) * repeat).div_ceil(PACK) + 1) as f32;
        let margin = MARGIN * k;
        // free space around them, but there is nothing to draw beyond the picture
        let around = |m: f32| -> Vec<[f32; 4]> { boxes.iter().map(|b| [(b[0] - m).max(0.0), (b[1] - m).max(0.0), (b[2] + m).min(full.0 as f32), (b[3] + m).min(full.1 as f32)]).collect() };
        let (boxes, least) = (around(margin), around(margin * 0.5));
        let size = shape(&boxes, area, ZOOM / k.max(0.5));
        Ok(Piece { numbers: numbers.to_vec(), repeat, full, size, windows: windows(&boxes, &least, size, full, ZOOM / k.max(0.5), repeat) })
    }
    /// that the model makes: 4n+1
    pub fn pictures(&self) -> usize {
        ((self.numbers.len() - 1) * self.repeat).next_multiple_of(PACK) + 1
    }
    /// Which drawing the model sees in its picture `i`: the first once, every other `repeat` times, the last
    /// until the end.
    fn seen(&self, i: usize) -> usize {
        i.div_ceil(self.repeat).min(self.numbers.len() - 1)
    }
    /// Write what the model reads: `keep` (what is known: the painted keys and the place), `guide` (how
    /// far everything is, where it may draw) and `mask.npy`.
    pub fn write(&self, shot: &Shot, keys: &[(usize, RgbImage)], to: &Path) -> Result<()> {
        let (w, h) = self.size;
        for d in ["keep", "guide"] {
            std::fs::create_dir_all(to.join(d)).map_err(|e| Error::io(to, e))?;
        }
        let save = |i: &RgbImage, p: PathBuf| i.save(&p).map_err(|e| Error::other(format!("{}: {e}", p.display())));
        let masks: Vec<Vec<bool>> = self
            .numbers
            .par_iter()
            .zip(&self.windows)
            .enumerate()
            .map(|(i, (k, area))| {
                let set = |dir: &Path| -> Result<RgbImage> {
                    let i = image::DynamicImage::ImageRgba8(read(&file(dir, *k))?).to_rgb8();
                    let s = i.width() as f32 / self.full.0 as f32;
                    Ok(cut(&i, area.map(|v| v * s), (w, h)))
                };
                // the ink lines dark in the depth: they say where an arm lies before the body
                let mut depth = set(&shot.depth)?;
                depth.pixels_mut().zip(set(&shot.lines)?.pixels()).for_each(|(d, l)| (0..3).for_each(|c| d[c] = (d[c] as f32 * (1.0 - l[c] as f32 / 255.0)).round() as u8));
                let (free, known) = match keys.iter().find(|x| x.0 == *k) {
                    Some((_, painted)) => (vec![false; (w * h) as usize], painted.clone()),
                    None => {
                        let f = shot.figure(*k, self.full)?;
                        let f = GrayImage::from_raw(w, h, resample::<1>(f.as_raw(), self.full, *area, (w, h))).unwrap();
                        let f = grown(&f, (GROW * self.full.0 as f32 / WIDE * w as f32 / (area[2] - area[0])).round().max(1.0) as usize);
                        // whole blocks of 8 x 8 pixels, as the model sees them
                        let mut block = vec![false; (w / 8 * (h / 8)) as usize];
                        f.enumerate_pixels().filter(|p| p.2[0] > 40).for_each(|(x, y, _)| block[(y / 8 * (w / 8) + x / 8) as usize] = true);
                        ((0..w * h).map(|i| block[(i / w / 8 * (w / 8) + i % w / 8) as usize]).collect(), shot.place(*k, *k, Vec2::ZERO, self.full)?)
                    }
                };
                let known = cut(&known, *area, (w, h));
                let either = |i: &RgbImage, on: bool| RgbImage::from_fn(w, h, |x, y| if free[(y * w + x) as usize] == on { *i.get_pixel(x, y) } else { image::Rgb([128; 3]) });
                let (keep, guide) = (either(&known, false), either(&depth, true));
                for n in (0..self.pictures()).filter(|n| self.seen(*n) == i) {
                    save(&keep, file(&to.join("keep"), n))?;
                    save(&guide, file(&to.join("guide"), n))?;
                }
                Ok(free)
            })
            .collect::<Result<_>>()?;
        let of = |picture: usize| &masks[self.seen(picture)];
        write_mask(&to.join("mask.npy"), self.size, self.pictures(), &|p, i| of(p)[i])
    }
    /// The drawings out of what the model wrote.
    pub fn read(&self, npy: &Path) -> Result<Vec<RgbImage>> {
        let all = read_pictures(npy, self.size, self.pictures())?;
        // the last of the same drawings is the cleanest: what the model packs together ends there
        Ok(all.into_iter().step_by(self.repeat).take(self.numbers.len()).collect())
    }
    /// Drawing `i` (or a larger, crisper version of it) at its place in a picture of the film.
    pub fn film(&self, i: usize, drawing: &RgbImage) -> RgbImage {
        let [x0, y0, x1, y1] = self.windows[i];
        let (kx, ky) = (drawing.width() as f32 / (x1 - x0), drawing.height() as f32 / (y1 - y0));
        cut(drawing, [-x0 * kx, -y0 * ky, (self.full.0 as f32 - x0) * kx, (self.full.1 as f32 - y0) * ky], self.full)
    }
    /// The model makes everything after a known drawing a little brighter, and from piece to piece that adds
    /// up. What it did is seen between a known drawing and those beside it, and is taken back in all.
    fn tones(&self, shot: &Shot, known: &[(usize, RgbImage)], picture: &(dyn Fn(usize) -> Result<RgbImage> + Sync)) -> Result<Vec<Option<Tone>>> {
        let small = (416, 416 * self.full.1 / self.full.0);
        let given = |i: usize| known.iter().find(|k| k.0 == self.numbers[i]).map(|k| &k.1);
        // the drawing right after a known one is a little brighter than the next ones: look at four
        let change = |at: usize, beside: &[usize]| -> Result<Option<Tone>> {
            let Some(right) = given(at) else { return Ok(None) };
            let on = |i: usize| Ok::<_, Error>(shrunk(&shot.figure(self.numbers[i], small)?, 1));
            let beside: Vec<usize> = beside.iter().copied().filter(|i| given(*i).is_none()).take(4).collect();
            let seen: Vec<(RgbImage, GrayImage)> = beside.par_iter().map(|i| Ok((fit(&picture(*i)?, small), on(*i)?))).collect::<Result<_>>()?;
            Ok(tone(&seen, &fit(right, small), &on(at)?))
        };
        let n = self.numbers.len();
        let mut out = vec![None; n];
        // where two known ones follow each other another place of the film begins
        let mut from = 0;
        for to in (1..=n).filter(|i| *i == n || given(*i - 1).is_some() && given(*i).is_some()) {
            let (first, last) = (from, to - 1);
            from = to;
            let ends = [change(first, &(first + 1..=last).collect::<Vec<_>>())?, change(last, &(first..last).rev().collect::<Vec<_>>())?];
            if let (Some(a), Some(b)) = (ends[0].or(ends[1]), ends[1].or(ends[0])) {
                (first..=last).filter(|i| given(*i).is_none()).for_each(|i| {
                    let k = (i - first) as f32 / (last - first).max(1) as f32;
                    out[i] = Some(std::array::from_fn(|c| a[c] * (1.0 - k) + b[c] * k));
                });
            }
        }
        Ok(out)
    }
    /// Which drawing is seen in picture `k`.
    pub fn drawing(&self, k: usize) -> usize {
        self.numbers.partition_point(|n| *n <= k).max(1) - 1
    }
    /// Cut drawing `i` out of its picture of the film (`colour`). What covers the place follows the drawing:
    /// inside of the figure of the scene everything, close around it what differs from the place, so no rim
    /// stays; further out only what has a colour of the figure (hair flies further than in 3D), because
    /// everything else there is place that the model made up.
    pub fn cel(&self, shot: &Shot, i: usize, colour: RgbImage) -> Result<Cel> {
        let n = self.numbers[i];
        let ([x0, y0, x1, y1], (w, h), (fw, fh)) = (self.windows[i], self.size, self.full);
        let (kx, ky) = (w as f32 / (x1 - x0), h as f32 / (y1 - y0));
        let s = fw as f32 / WIDE;
        let r = |v: f32| (v * s).round().max(1.0) as usize;
        let figure = shot.figure(n, self.full)?;
        let core = shrunk(&figure, r(3.0));
        let near = image::imageops::fast_blur(&grown(&figure, r(20.0)), 5.0 * s);
        let rim = grown(&figure, r(4.0));
        let place = shot.place(n, n, Vec2::ZERO, self.full)?;
        let mut other = GrayImage::new(fw, fh);
        other.pixels_mut().zip(colour.pixels()).zip(place.pixels()).for_each(|((o, a), b)| {
            let d = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap() as f32;
            o[0] = ((d - 14.0) / 22.0 * 255.0).clamp(0.0, 255.0) as u8;
        });
        let (mut other, own) = (quiet(&other), quiet(&own_colours(&colour, &core, &near, (48.0 * s) as u32)));
        other.pixels_mut().zip(rim.pixels()).zip(own.pixels()).for_each(|((o, r), c)| o[0] = (o[0] as u32 * r[0].max(c[0]) as u32 / 255) as u8);
        let other = image::imageops::fast_blur(&other, 0.7);
        let mut alpha = GrayImage::new(fw, fh);
        // nothing from beyond the window; at the edge of the picture it goes on
        let edge = |v: f32, n: u32| (v.min(n as f32 - v) + 1.5).clamp(0.0, 1.0);
        for (x, y, a) in alpha.enumerate_pixels_mut() {
            let v = |i: &GrayImage| i.get_pixel(x, y)[0] as f32;
            a[0] = (v(&core).max(v(&other) * v(&near) / 255.0) * edge((x as f32 + 0.5 - x0) * kx, w) * edge((y as f32 + 0.5 - y0) * ky, h)).round() as u8;
        }
        Ok(Cel { i, colour, alpha })
    }
    /// Picture `k` of the film: the drawing on the place.
    pub fn lay(&self, shot: &Shot, cel: &Cel, k: usize) -> Result<RgbImage> {
        let n = self.numbers[cel.i];
        let d = shot.shift(n, k, self.full)?;
        let mut out = shot.place(k, n, d, self.full)?;
        let (w, h) = (self.full.0 as f32, self.full.1 as f32);
        let slid = (d.length() >= 0.02).then(|| cut(&cel.colour, [-d.x, -d.y, w - d.x, h - d.y], self.full));
        let alpha = moved(&cel.alpha, d);
        out.pixels_mut().zip(slid.as_ref().unwrap_or(&cel.colour).pixels()).zip(alpha.pixels()).for_each(|((p, q), a)| {
            p.0 = std::array::from_fn(|c| (p[c] as f32 + (q[c] as f32 - p[c] as f32) * a[0] as f32 / 255.0).round() as u8);
        });
        Ok(out)
    }
    /// Everything that decides how a piece will look, as a name: `words` are the prompt, the seed and the like.
    pub fn name(shot: &Shot, numbers: &[usize], keys: &[(usize, RgbImage)], words: &str) -> Result<String> {
        let mut h = std::hash::DefaultHasher::new();
        // when the way of drawing changes, older pieces do not count
        (1u32, words, numbers).hash(&mut h);
        let places = if shot.painted.is_empty() { vec![shot.place.clone()] } else { vec![] };
        for d in [&shot.depth, &shot.lines].into_iter().chain(&shot.masks).chain(&shot.shadows).chain(&places) {
            for k in numbers {
                std::fs::read(file(d, *k)).unwrap_or_default().hash(&mut h);
            }
        }
        for (k, i) in shot.painted.iter().chain(keys.iter().filter(|k| numbers.contains(&k.0))) {
            (k, i.as_raw()).hash(&mut h);
        }
        if !shot.painted.is_empty() {
            std::fs::read(shot.dir.join("camera.json")).unwrap_or_default().hash(&mut h);
        }
        Ok(format!("{:016x}", h.finish()))
    }
    /// Keep the drawings: a long shot goes on where it was stopped, and only what changed is drawn again.
    /// `used`: names of pieces that must stay.
    pub fn keep(&self, drawings: &[RgbImage], home: &Path, name: &str, used: &[String]) -> Result<()> {
        let all = home.join("drawn");
        let (to, half) = (all.join(name), all.join(format!("{name}.part")));
        _ = std::fs::remove_dir_all(&half);
        std::fs::create_dir_all(&half).map_err(|e| Error::io(&half, e))?;
        for (i, d) in drawings.iter().enumerate() {
            d.save(file(&half, i)).map_err(|e| Error::other(format!("{}: {e}", half.display())))?;
        }
        let v = serde_json::json!({ "numbers": self.numbers, "repeat": self.repeat, "full": [self.full.0, self.full.1], "size": [self.size.0, self.size.1], "windows": self.windows });
        std::fs::write(half.join("piece.json"), v.to_string()).map_err(|e| Error::io(&half, e))?;
        _ = std::fs::remove_dir_all(&to);
        std::fs::rename(&half, &to).map_err(|e| Error::io(&to, e))?;
        // the newest are enough
        let mut old: Vec<_> = std::fs::read_dir(&all).into_iter().flatten().flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
        old.sort();
        old.iter().rev().skip(KEPT).filter(|(_, p)| !p.file_name().is_some_and(|n| used.iter().any(|u| **u == *n))).for_each(|(_, p)| _ = std::fs::remove_dir_all(p));
        Ok(())
    }
    /// A piece that was drawn before.
    pub fn kept(home: &Path, name: &str) -> Option<(Piece, Vec<RgbImage>)> {
        let dir = home.join("drawn").join(name);
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("piece.json")).ok()?).ok()?;
        let n = |v: &serde_json::Value| v.as_u64().map(|n| n as usize);
        let two = |v: &serde_json::Value| Some((n(&v[0])? as u32, n(&v[1])? as u32));
        let windows = v["windows"].as_array()?.iter().map(|w| Some([w[0].as_f64()? as f32, w[1].as_f64()? as f32, w[2].as_f64()? as f32, w[3].as_f64()? as f32])).collect::<Option<Vec<_>>>()?;
        let p = Piece { numbers: v["numbers"].as_array()?.iter().map(n).collect::<Option<_>>()?, repeat: n(&v["repeat"])?.max(1), full: two(&v["full"])?, size: two(&v["size"])?, windows };
        let d = (0..p.windows.len()).map(|i| Some(read(&file(&dir, i)).ok().map(|i| image::DynamicImage::ImageRgba8(i).to_rgb8()).filter(|i| i.dimensions() == p.size)?)).collect::<Option<Vec<_>>>()?;
        (!d.is_empty() && p.numbers.len() == d.len()).then_some((p, d))
    }
    /// How crisp the figure is in each drawing, against the usual one: far below 1 is a smear.
    pub fn crispness(&self, shot: &Shot, drawings: &[RgbImage]) -> Result<Vec<f32>> {
        let v: Vec<f32> = self
            .numbers
            .iter()
            .zip(&self.windows)
            .zip(drawings)
            .collect::<Vec<_>>()
            .par_iter()
            .map(|((k, area), i)| {
                let m = shot.figure(**k, self.full)?;
                let m = resample::<1>(m.as_raw(), self.full, **area, self.size);
                let (w, h) = (self.size.0 as usize, self.size.1 as usize);
                let g: Vec<f32> = i.pixels().map(|p| p[0] as f32 * 0.3 + p[1] as f32 * 0.59 + p[2] as f32 * 0.11).collect();
                let mut e: Vec<f32> = (1..h - 1).flat_map(|y| (1..w - 1).map(move |x| y * w + x)).filter(|j| m[*j] > 200).map(|j| (g[j - 1] + g[j + 1] + g[j - w] + g[j + w] - 4.0 * g[j]).abs()).collect();
                e.sort_by(f32::total_cmp);
                // lines are a small part of a figure
                let top = &e[e.len() * 9 / 10..];
                Ok(top.iter().sum::<f32>() / top.len().max(1) as f32)
            })
            .collect::<Result<_>>()?;
        let mut s = v.clone();
        s.sort_by(f32::total_cmp);
        let usual = s.get(s.len() / 2).copied().unwrap_or(1.0).max(1e-3);
        Ok(v.into_iter().map(|x| x / usual).collect())
    }
}

/// A piece whose drawings lie in the folder of the kept ones: a long shot does not fill the memory.
pub struct Drawn {
    pub piece: Piece,
    pub name: String,
    dir: PathBuf,
    crisp: bool,
    tones: Vec<Option<Tone>>,
}
impl Drawn {
    /// Where the crisp version of drawing `i` belongs.
    pub fn crisp_file(home: &Path, name: &str, i: usize) -> PathBuf {
        home.join("drawn").join(name).join(format!("crisp{i:04}.png"))
    }
    /// `known`: the pictures of the film that the model was given.
    pub fn new(shot: &Shot, piece: Piece, home: &Path, name: &str, crisp: bool, known: &[(usize, RgbImage)]) -> Result<Drawn> {
        let mut d = Drawn { dir: home.join("drawn").join(name), name: name.to_string(), piece, crisp, tones: vec![] };
        d.tones = d.piece.tones(shot, known, &|i| d.plain(i))?;
        Ok(d)
    }
    fn plain(&self, i: usize) -> Result<RgbImage> {
        let rgb = |p: PathBuf| read(&p).map(|i| image::DynamicImage::ImageRgba8(i).to_rgb8());
        let crisp = self.dir.join(format!("crisp{i:04}.png"));
        if self.crisp && crisp.is_file() { rgb(crisp) } else { Ok(self.piece.film(i, &rgb(file(&self.dir, i))?)) }
    }
    /// Drawing `i` in a picture of the film, only right inside of its window.
    pub fn picture(&self, i: usize) -> Result<RgbImage> {
        let mut d = self.plain(i)?;
        if let Some(m) = self.tones.get(i).copied().flatten() {
            let w = d.width() as usize * 3;
            d.as_flat_samples_mut().samples.par_chunks_mut(w).for_each(|row| row.chunks_exact_mut(3).for_each(|p| {
                let x = colour([p[0], p[1], p[2]]);
                (0..3).for_each(|c| p[c] = (p[c] as f32 + m[c].dot(x).clamp(-10.0, 10.0)).round() as u8);
            }));
        }
        Ok(d)
    }
    pub fn cel(&self, shot: &Shot, i: usize) -> Result<Cel> {
        self.piece.cel(shot, i, self.picture(i)?)
    }
}
/// Where, `near` the figures, the picture has a colour that is also seen in their `core` not far away.
fn own_colours(i: &RgbImage, core: &GrayImage, near: &GrayImage, cell: u32) -> GrayImage {
    let cell = cell.max(8);
    let (w, h) = i.dimensions();
    let (cw, ch) = (w.div_ceil(cell) as usize, h.div_ceil(cell) as usize);
    let kind = |p: &image::Rgb<u8>| p.0.map(|v| (v >> 4) as usize);
    let mut seen = vec![0u16; cw * ch << 12];
    let mut whole = vec![0u32; cw * ch];
    for ((x, y, p), c) in i.enumerate_pixels().zip(core.pixels()) {
        if c[0] > 200 {
            let k = kind(p);
            let n = &mut seen[(((y / cell) as usize * cw + (x / cell) as usize) << 12) + (k[0] << 8 | k[1] << 4 | k[2])];
            *n = n.saturating_add(1);
            whole[(y / cell) as usize * cw + (x / cell) as usize] += 1;
        }
    }
    // a few dots of ink are no reason: every beam behind an arm is as dark
    let enough = cell * cell / 80;
    let mut out = GrayImage::new(w, h);
    out.as_flat_samples_mut().samples.par_chunks_mut(w as usize).enumerate().for_each(|(y, row)| {
        let mut before = ([usize::MAX; 3], 0, false);
        for (x, o) in row.iter_mut().enumerate() {
            if near.get_pixel(x as u32, y as u32)[0] == 0 || core.get_pixel(x as u32, y as u32)[0] > 200 {
                continue;
            }
            let (k, at) = (kind(i.get_pixel(x as u32, y as u32)), x / cell as usize);
            if (before.0, before.1) != (k, at) {
                let (cx, cy) = (at, y / cell as usize);
                let around = |v: usize, n: usize| v.saturating_sub(1)..(v + 2).min(n);
                let (mut n, mut all) = (0u32, 0);
                for c in around(cy, ch).flat_map(|b| around(cx, cw).map(move |a| b * cw + a)) {
                    all += whole[c];
                    for (r, g) in around(k[0], 16).flat_map(|r| around(k[1], 16).map(move |g| (r, g))) {
                        n += around(k[2], 16).map(|b| seen[(c << 12) + (r << 8 | g << 4 | b)] as u32).sum::<u32>();
                    }
                }
                before = (k, at, n >= enough.max(all / 20));
            }
            *o = if before.2 { 255 } else { 0 };
        }
    });
    out
}

/// A drawing in the size of the film, and how much of it covers the place.
pub struct Cel {
    /// number of the drawing in its piece
    pub i: usize,
    pub colour: RgbImage,
    pub alpha: GrayImage,
}

/// Width and height of the window: `area` pixels in the shape that shows the figures largest, but never
/// more than `zoom` times as large as they are.
fn shape(boxes: &[[f32; 4]], area: f32, zoom: f32) -> (u32, u32) {
    let need = |w: f32, h: f32| boxes.iter().map(|b| ((b[2] - b[0]) / w).max((b[3] - b[1]) / h)).sum::<f32>() / boxes.len() as f32;
    let sides = |r: f32, area: f32| ((area * r).sqrt(), (area / r).sqrt());
    let best = (0..=40).map(|i| 0.4 * 1.0474f32.powi(i)).min_by(|a, b| { let n = |r: f32| { let (w, h) = sides(r, area); need(w, h) }; n(*a).total_cmp(&n(*b)) }).unwrap();
    let (w, h) = sides(best, area);
    // drawing it larger than that shows nothing new
    let k = (need(w, h) * zoom).min(1.0);
    let step = |v: f32| ((v * k / 16.0) as u32 * 16).clamp(256, 1280);
    (step(w), step(h))
}
/// What to add to red, green and blue, for a [`colour`].
type Tone = [Vec4; 3];
fn colour(p: [u8; 3]) -> Vec4 {
    let c = |i: usize| p[i] as f32 / 128.0 - 1.0;
    vec4(c(0), c(1), c(2), 1.0)
}
/// The small change of colour that makes the `seen` pictures the `right` one, from the smooth places inside of
/// the figures that hardly differ. `None` when there are too few of them.
fn tone(seen: &[(RgbImage, GrayImage)], right: &RgbImage, there: &GrayImage) -> Option<Tone> {
    let (w, h) = right.dimensions();
    let far = |a: &image::Rgb<u8>, b: &image::Rgb<u8>| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap();
    let smooth = |i: &RgbImage, x: u32, y: u32| [(x + 1, y), (x, y + 1), (x - 1, y), (x, y - 1)].iter().all(|q| far(i.get_pixel(x, y), i.get_pixel(q.0, q.1)) < 7);
    let mut list = vec![];
    let mut often = std::collections::HashMap::new();
    for ((seen, on), x, y) in seen.iter().flat_map(|s| (1..h - 1).flat_map(move |y| (1..w - 1).map(move |x| (s, x, y)))) {
        let (p, q) = (seen.get_pixel(x, y), right.get_pixel(x, y));
        if on.get_pixel(x, y)[0] > 200 && there.get_pixel(x, y)[0] > 200 && far(p, q) < 15 && smooth(seen, x, y) && smooth(right, x, y) {
            let kind = p.0.map(|v| v / 24);
            *often.entry(kind).or_insert(0u32) += 1;
            list.push((kind, colour(p.0), std::array::from_fn::<f32, 3, _>(|c| q[c] as f32 - p[c] as f32)));
        }
    }
    if list.len() < 150 {
        return None;
    }
    // small patches of a colour count as well as the big ones, nearly
    let (mut m, mut v, mut all) = (Mat4::ZERO, [Vec4::ZERO; 3], 0.0);
    for (kind, x, d) in list {
        let k = 1.0 / (often[&kind] as f32).sqrt();
        m += Mat4::from_cols(x * x.x, x * x.y, x * x.z, x) * k;
        (0..3).for_each(|c| v[c] += x * d[c] * k);
        all += k;
    }
    // colours that are not seen here stay nearly as they are
    let m = (m + Mat4::from_diagonal(vec4(4e-3, 4e-3, 4e-3, 1e-3) * all)).inverse();
    Some(v.map(|v| m * v)).filter(|t| t.iter().all(|v| v.is_finite()))
}
/// Windows that hold the figures (`boxes` with the free space around them, `least` with the least that must
/// stay) and move softly. They stay in the picture: nothing is known beyond it. One that would be larger is
/// pressed together a little.
fn windows(boxes: &[[f32; 4]], least: &[[f32; 4]], (w, h): (u32, u32), full: (u32, u32), zoom: f32, repeat: usize) -> Vec<[f32; 4]> {
    let (w, h) = (w as f32, h as f32);
    let soft = |v: Vec<f32>, s: f32| -> Vec<f32> {
        let g: Vec<f32> = (-12..=12).map(|i| (-0.5 * (i as f32 / s).powi(2)).exp()).collect();
        let sum: f32 = g.iter().sum();
        (0..v.len() as i32).map(|i| g.iter().zip(-12..).map(|(g, k)| g * v[(i + k).clamp(0, v.len() as i32 - 1) as usize]).sum::<f32>() / sum).collect()
    };
    // a drawing that has a pack for itself may lie anywhere
    let (slow, fast) = if repeat == 1 { (3.0, 2.0) } else { (1.0, 0.7) };
    // pixels of the picture for one of the window
    let need = soft(boxes.iter().map(|b| ((b[2] - b[0]) / w).max((b[3] - b[1]) / h).max(1.0 / zoom)).collect(), slow);
    let cx = soft(boxes.iter().map(|b| (b[0] + b[2]) * 0.5).collect(), fast);
    let cy = soft(boxes.iter().map(|b| (b[1] + b[3]) * 0.5).collect(), fast);
    least
        .iter()
        .enumerate()
        .map(|(i, b)| {
            // moving softly must not cut anything off
            let n = need[i].max(2.0 * ((b[2] - cx[i]).max(cx[i] - b[0])) / w).max(2.0 * ((b[3] - cy[i]).max(cy[i] - b[1])) / h);
            let inside = |c: f32, size: f32, all: f32| { let size = size.min(all); let a = (c - size * 0.5).clamp(0.0, all - size); (a, a + size) };
            let ((x0, x1), (y0, y1)) = (inside(cx[i], w * n, full.0 as f32), inside(cy[i], h * n, full.1 as f32));
            [x0, y0, x1, y1]
        })
        .collect()
}
/// The mask as the model wants it: every block of 8 x 8 pixels is a stack of 64 numbers, and four
/// pictures (after the first) are one.
fn write_mask(to: &Path, (w, h): (u32, u32), pictures: usize, free: &(dyn Fn(usize, usize) -> bool + Sync)) -> Result<()> {
    let (w, h) = (w as usize, h as usize);
    let (bw, bh, packs) = (w / 8, h / 8, (pictures - 1) / PACK + 1);
    let mut head = format!("{{'descr': '<f4', 'fortran_order': False, 'shape': (1, 64, {packs}, {bh}, {bw}), }}");
    head.push_str(&" ".repeat((64 - (10 + head.len() + 1) % 64) % 64));
    head.push('\n');
    let mut out = b"\x93NUMPY\x01\x00".to_vec();
    out.extend((head.len() as u16).to_le_bytes());
    out.extend(head.as_bytes());
    for c in 0..64 {
        for t in 0..packs {
            for y in 0..bh {
                for x in 0..bw {
                    let i = (y * 8 + c / 8) * w + x * 8 + c % 8;
                    let on = if t == 0 { free(0, i) } else { (PACK * t - 3..=PACK * t).any(|p| free(p, i)) };
                    out.extend((on as u8 as f32).to_le_bytes());
                }
            }
        }
    }
    std::fs::File::create(to).and_then(|mut f| f.write_all(&out)).map_err(|e| Error::io(to, e))
}
/// Pictures out of an array file: numbers 0 to 1, or bytes, with the axes in any usual order.
fn read_pictures(at: &Path, (w, h): (u32, u32), n: usize) -> Result<Vec<RgbImage>> {
    let d = std::fs::read(at).map_err(|e| Error::io(at, e))?;
    let bad = |why: &str| Error::other(format!("the model wrote something unexpected ({why}); try again, or call gen.setup to check the files"));
    if d.len() < 12 || &d[..6] != b"\x93NUMPY" {
        return Err(bad("no array"));
    }
    let (from, len) = if d[6] == 1 { (10, u16::from_le_bytes([d[8], d[9]]) as usize) } else { (12, u32::from_le_bytes([d[8], d[9], d[10], d[11]]) as usize) };
    let head = String::from_utf8_lossy(d.get(from..from + len).ok_or_else(|| bad("cut off"))?).to_string();
    let data = &d[from + len..];
    let dims: Vec<usize> = head.split("'shape':").nth(1).and_then(|s| s.split('(').nth(1)?.split(')').next().map(|s| s.split(',').filter_map(|x| x.trim().parse().ok()).collect())).ok_or_else(|| bad("no shape"))?;
    let floats = head.contains("'<f4'");
    if !(floats || head.contains("'|u1'")) || head.contains("'fortran_order': True") || data.len() != dims.iter().product::<usize>() * if floats { 4 } else { 1 } {
        return Err(bad(&head));
    }
    let step = |axis: usize| dims[axis + 1..].iter().product::<usize>();
    let axes: Vec<usize> = (0..dims.len()).filter(|a| dims[*a] != 1).collect();
    let (w, h) = (w as usize, h as usize);
    // colours, pictures, rows, columns in the orders that programs use
    let order = [[3, n, h, w], [n, 3, h, w], [n, h, w, 3], [h, w, n, 3]].into_iter().zip([[0, 1, 2, 3], [1, 0, 2, 3], [3, 0, 1, 2], [3, 2, 0, 1]]).find(|(o, _)| axes.iter().map(|a| dims[*a]).eq(o.iter().copied()));
    let Some((_, at)) = order else { return Err(bad(&format!("{dims:?} instead of {n} pictures of {w} x {h}"))) };
    let [sc, sn, sh, sw] = at.map(|i| step(axes[i]));
    let value = |i: usize| if floats { (f32::from_le_bytes([data[i * 4], data[i * 4 + 1], data[i * 4 + 2], data[i * 4 + 3]]).clamp(0.0, 1.0) * 255.0).round() as u8 } else { data[i] };
    Ok((0..n).into_par_iter().map(|t| RgbImage::from_fn(w as u32, h as u32, |x, y| image::Rgb([0, 1, 2].map(|c| value(c * sc + t * sn + y as usize * sh + x as usize * sw))))).collect())
}

/// A small shot for tests: a red block on a striped place while the camera turns. It creeps along, or `runs`
/// with the camera behind it. Writes the guide and gives the true picture `k` in a size.
#[doc(hidden)]
pub fn made_up(dir: &Path, pictures: usize, runs: bool) -> impl Fn(usize, (u32, u32)) -> RgbImage + Sync + Copy {
    let (w, h) = (416u32, 232u32);
    let turn = |k: usize| (k as f32 - 1.0) * 0.012;
    let place = move |k: usize, (w, h): (u32, u32)| RgbImage::from_fn(w, h, |x, y| {
        let a = turn(k) + (((x as f32 + 0.5) / w as f32 * 2.0 - 1.0) * 0.6).atan();
        image::Rgb([(120.0 + 60.0 * (a * 9.0).sin()) as u8, (130.0 + 50.0 * (a * 5.0).cos()) as u8, (90.0 + 80.0 * y as f32 / h as f32) as u8])
    });
    // where it is, seen from the camera; and its corners in parts of the width and height
    let way = move |k: usize| if runs { 0.011 } else { 0.003 } * k as f32 - 0.05;
    let block = move |k: usize| { let c = (way(k) - turn(k)).tan() / 0.6 * 0.5 + 0.5; [c - 0.05, 0.3, c + 0.05, 0.8] };
    let is_in = move |b: [f32; 4], x: u32, y: u32, (w, h): (u32, u32)| { let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32); u > b[0] && u < b[2] && v > b[1] && v < b[3] };
    let truth = move |k: usize, size: (u32, u32)| { let mut p = place(k, size); let b = block(k); p.enumerate_pixels_mut().filter(|q| is_in(b, q.0, q.1, size)).for_each(|q| { let line = ((q.1 as f32 + 0.5) / size.1 as f32 * 20.0).fract() < 0.2; q.2.0 = if line { [60, 10, 20] } else { [210, 40, 30 + (q.1 * 160 / size.1) as u8] } }); p };
    let (mut cameras, mut joints) = (vec![], vec![]);
    for d in ["place", "depth", "lines", "mask_Block", "keys"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    let tall = 0.6 * h as f32 / w as f32;
    for k in 1..=pictures {
        place(k, (w, h)).save(file(&dir.join("place"), k)).unwrap();
        let on = |v: u8, o: u8| RgbImage::from_fn(w, h, |x, y| image::Rgb([if is_in(block(k), x, y, (w, h)) { v } else { o }; 3]));
        on(255, 0).save(file(&dir.join("mask_Block"), k)).unwrap();
        on(230, 40).save(file(&dir.join("depth"), k)).unwrap();
        // one line across everything
        RgbImage::from_fn(w, h, |_, y| image::Rgb([if y == h / 2 { 255 } else { 0 }; 3])).save(file(&dir.join("lines"), k)).unwrap();
        let (s, c) = turn(k).sin_cos();
        cameras.push(serde_json::json!({ "picture": k, "right": [c, -s, 0.0], "up": [0.0, 0.0, 1.0], "direction": [s, c, 0.0], "position": [0.0, 0.0, 0.0], "half_width_over_distance": 0.6, "half_height_over_distance": tall }));
        let (s, c) = way(k).sin_cos();
        joints.push(serde_json::json!({ "picture": k, "people": { "Block": { "neck_hips_head_arms_legs": [[5.0 * s, 5.0 * c, 1.0], [5.0 * s, 5.0 * c, 0.0], [5.0 * s, 5.0 * c, -3.0 * tall]] } } }));
    }
    let write = |n: &str, v: serde_json::Value| std::fs::write(dir.join(n), v.to_string()).unwrap();
    write("camera.json", cameras.into());
    write("joints.json", joints.into());
    write("frames.json", serde_json::json!({ "fps": 24.0, "size": [w, h], "pictures": pictures, "keys": [{ "name": "starts", "picture": 1 }, { "name": "ends", "picture": pictures }] }));
    truth
}
/// What a perfect model would write for a piece, for tests: the true pictures as an array file.
#[doc(hidden)]
pub fn made_up_answer(p: &Piece, truth: impl Fn(usize, (u32, u32)) -> RgbImage + Sync, to: &Path) {
    let pics: Vec<RgbImage> = p.numbers.par_iter().zip(&p.windows).map(|(n, a)| cut(&truth(*n, p.full), *a, p.size)).collect();
    let mut head = format!("{{'descr': '<f4', 'fortran_order': False, 'shape': (1, 3, {}, {}, {}), }}", p.pictures(), p.size.1, p.size.0);
    head.push_str(&" ".repeat((64 - (10 + head.len() + 1) % 64) % 64));
    head.push('\n');
    let mut out = b"\x93NUMPY\x01\x00".to_vec();
    out.extend((head.len() as u16).to_le_bytes());
    out.extend(head.as_bytes());
    for c in 0..3 {
        for i in 0..p.pictures() {
            pics[p.seen(i)].pixels().for_each(|q| out.extend((q[c] as f32 / 255.0).to_le_bytes()));
        }
    }
    std::fs::write(to, out).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("genga-follow-{name}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    #[test]
    fn a_shot_is_cut_at_its_keys() {
        let cut = |first, last, keys: &[usize], hold, repeat| -> Result<Vec<(usize, usize)>> {
            let n = drawings(first, last, keys, hold)?;
            Ok(pieces(&n, keys, repeat)?.iter().map(|(a, b)| (n[*a], n[*b])).collect())
        };
        // six drawings at a time, at the keys where there are some
        assert_eq!(cut(1, 145, &[1, 73, 97, 145], 4.0, 4).unwrap(), [(1, 25), (25, 49), (49, 73), (73, 97), (97, 121), (121, 145)]);
        // between two keys a little longer, so that no piece hangs on a drawing
        assert_eq!(cut(1, 26, &[1, 9, 25], 2.0, 4).unwrap(), [(1, 9), (9, 25)]);
        assert_eq!(cut(1, 19, &[1, 19], 2.0, 4).unwrap().len(), 2);
        assert_eq!(cut(1, 33, &[1, 9], 2.0, 4).unwrap(), [(1, 9), (9, 21), (21, 33)]);
        // the start needs no key if the end of the piece has one
        assert_eq!(cut(1, 26, &[13], 2.0, 4).unwrap(), [(1, 13), (13, 25)]);
        // seen once: four times as many at a time
        assert_eq!(cut(1, 97, &[1, 25, 33, 49, 73, 93], 1.0, 1).unwrap(), [(1, 25), (25, 49), (49, 73), (73, 97)]);
        // keys anywhere, and 12 drawings a second out of 16 pictures
        let n = drawings(1, 65, &[1, 27, 38, 56], 16.0 / 12.0).unwrap();
        assert!([1, 27, 38, 56].iter().all(|k| n.contains(k)) && n.windows(2).all(|w| (1..=2).contains(&(w[1] - w[0]))) && (48..=50).contains(&n.len()), "{n:?}");
        for (a, b, keys, hold, repeat, words) in [
            (1, 33, &[1][..], 13.0, 4, "1 to 12"),
            (1, 33, &[1], 1.0, 3, "four times as quick"),
            (1, 33, &[40], 1.0, 1, "Paint picture 1 "),
            (1, 49, &[33], 2.0, 4, "between picture 1 and 13"),
            (3, 3, &[3], 2.0, 4, "larger"),
            (3, 4, &[3], 2.0, 4, "single drawing"),
        ] {
            let e = cut(a, b, keys, hold, repeat).unwrap_err().to_string();
            assert!(e.contains(words), "{e}");
        }
    }
    #[test]
    fn the_film_is_what_the_scene_did() {
        let dir = folder("film");
        let full = (832, 464);
        for (hold, repeat, runs, joints) in [(1, 1, true, true), (4, 4, false, true), (4, 4, true, true), (4, 4, true, false)] {
            let truth = made_up(&dir, 18, runs);
            if !joints {
                std::fs::remove_file(dir.join("joints.json")).unwrap();
            }
            let shot = Shot::open(&dir, None).unwrap();
            assert_eq!((shot.pictures, shot.keys.len(), shot.height(1664), shot.hold()), (18, 2, 928, 2.0));
            let p = Piece::plan(&shot, &(1..=17).step_by(hold).collect::<Vec<_>>(), repeat, full, 4000.0).unwrap();
            let (w, h) = p.size;
            assert!(w % 16 == 0 && h % 16 == 0 && (w * h / 256 * 5) as f32 <= 4000.0 && h > w, "{:?}", p.size);
            let at = dir.join(format!("job{hold}"));
            p.write(&shot, &[(1, truth(1, full)), (17, truth(17, full))], &at).unwrap();
            assert_eq!(std::fs::read_dir(at.join("keep")).unwrap().count(), 17);
            // the first is all known, the others only outside of the figure
            let pic = |d: &str, k: usize| image::open(file(&at.join(d), k)).unwrap().to_rgb8();
            assert!(pic("guide", 0).pixels().all(|q| q.0 == [128; 3]) && pic("guide", 16).pixels().all(|q| q.0 == [128; 3]));
            let (keep, guide) = (pic("keep", 8), pic("guide", 8));
            let free = guide.pixels().filter(|q| q.0 != [128; 3]).count();
            // the lines are dark in it
            assert!((0..h).any(|y| guide.get_pixel(w / 2, y)[0] < 60) && guide.get_pixel(w / 2, h / 4)[0] > 200);
            assert!(free > (w * h / 5) as usize && free < (w * h) as usize && keep.pixels().zip(guide.pixels()).all(|(a, b)| a.0 == [128; 3] || b.0 == [128; 3]));
            let mask = std::fs::read(at.join("mask.npy")).unwrap();
            let start = 10 + u16::from_le_bytes([mask[8], mask[9]]) as usize;
            assert!(start % 64 == 0 && mask.len() - start == (w * h) as usize * 5 * 4);
            // a pack is free where any of its pictures is: never less than picture 8 alone
            let ones = |t: usize| { let one = (w * h / 64) as usize; (0..64).map(|c| (0..one).filter(|i| mask[start + ((c * 5 + t) * one + i) * 4 + 2] != 0).count()).sum::<usize>() };
            assert!(ones(0) == 0 && ones(2) >= free, "{} {free}", ones(2));

            let npy = dir.join("drawn.npy");
            made_up_answer(&p, truth, &npy);
            let d = p.read(&npy).unwrap();
            assert_eq!(d.len(), if hold == 1 { 17 } else { 5 });
            // kept for later, and only for the same words
            let name = |words: &str| Piece::name(&shot, &p.numbers, &[], words).unwrap();
            p.keep(&d, &dir, &name("runs"), &[]).unwrap();
            let (q, e) = Piece::kept(&dir, &name("runs")).unwrap();
            assert!(q.windows == p.windows && q.size == p.size && e == d && Piece::kept(&dir, &name("walks")).is_none());
            // the model draws brighter and brighter; the known drawings say by how much
            let bright: Vec<RgbImage> = d.iter().enumerate().map(|(i, d)| { let mut d = d.clone(); if i > 0 { d.pixels_mut().for_each(|p| p.0 = [p[0] as f32 * 1.015, p[1] as f32 + 3.0, p[2] as f32 * 1.045].map(|v| v.round().min(255.0) as u8)); } d }).collect();
            let off = |a: &RgbImage, b: &RgbImage| a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / a.as_raw().len() as f32;
            p.keep(&bright, &dir, "bright", &[]).unwrap();
            let steady = Drawn::new(&shot, p.clone(), &dir, "bright", true, &[(1, truth(1, full))]).unwrap();
            let bare = Drawn::new(&shot, p.clone(), &dir, "bright", true, &[]).unwrap();
            for i in 0..d.len() {
                let right = p.film(i, &d[i]);
                let (a, b) = (off(&steady.picture(i).unwrap(), &right), off(&bare.picture(i).unwrap(), &right));
                assert!(a < 1.1 && (i == 0 || b > 2.0), "{i}: {a} {b}");
            }
            // a crisp version takes its place
            d[1].save(Drawn::crisp_file(&dir, "bright", 1)).unwrap();
            assert!(bare.picture(1).unwrap() == d[1] && Drawn::new(&shot, p.clone(), &dir, "bright", false, &[]).unwrap().picture(1).unwrap() != d[1]);
            let mut soft = d.clone();
            soft[2] = image::imageops::fast_blur(&soft[2], 3.0);
            let (a, b) = (p.crispness(&shot, &d).unwrap(), p.crispness(&shot, &soft).unwrap());
            assert!(a.iter().all(|c| *c > 0.7) && b[2] < 0.5 && b[1] > 0.7, "{a:?} {b:?}");
            for k in [1, 6, 8, 12, 17, 18] {
                // a held drawing goes along with the figure
                let (a, b) = (p.lay(&shot, &p.cel(&shot, p.drawing(k), p.film(p.drawing(k), &d[p.drawing(k)])).unwrap(), k).unwrap(), truth(k, full));
                let off = a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / a.as_raw().len() as f32;
                assert!(off < 1.2, "hold {hold}, runs {runs}, joints {joints}, picture {k}: {off}");
            }
        }
        // another order of the axes, and bytes
        let n = dir.join("bytes.npy");
        let head = format!("{:<117}\n", "{'descr': '|u1', 'fortran_order': False, 'shape': (2, 16, 32, 3), }");
        let mut b = b"\x93NUMPY\x01\x00".to_vec();
        b.extend((head.len() as u16).to_le_bytes());
        b.extend(head.as_bytes());
        b.extend((0..2 * 16 * 32 * 3).map(|i| (i % 251) as u8));
        std::fs::write(&n, &b).unwrap();
        let v = read_pictures(&n, (32, 16), 2).unwrap();
        assert!(v[1].get_pixel(3, 2).0 == [0, 1, 2].map(|c| ((16 * 32 * 3 + (2 * 32 + 3) * 3 + c) % 251) as u8));
        assert!(read_pictures(&n, (32, 16), 3).unwrap_err().to_string().contains("instead of 3"));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn windows_stay_in_the_picture() {
        let full = (1664, 928);
        // she fills it, she is at its edge, she is small in the middle
        for b in [[0.0, 0.0, 1664.0, 928.0], [1200.0, 100.0, 1664.0, 928.0], [600.0, 300.0, 800.0, 700.0], [0.0, 500.0, 1664.0, 928.0]] {
            for size in [(864, 464), (480, 720), (720, 480)] {
                let w = windows(&[b; 5], &[b; 5], size, full, 1.6, 4);
                for w in w {
                    assert!(w[0] >= 0.0 && w[1] >= 0.0 && w[2] <= 1664.0 && w[3] <= 928.0, "{w:?}");
                    assert!(w[0] <= b[0] + 0.1 && w[1] <= b[1] + 0.1 && w[2] >= b[2] - 0.1 && w[3] >= b[3] - 0.1, "{w:?} does not hold {b:?}");
                }
            }
        }
    }
    #[test]
    fn hair_flies_out_and_invented_place_does_not() {
        let dir = folder("cut");
        _ = made_up(&dir, 2, false);
        let size = (832, 464);
        let shot = Shot::open(&dir, None).unwrap();
        let p = Piece { numbers: vec![1], repeat: 4, full: size, size, windows: vec![[0.0, 0.0, 832.0, 464.0]] };
        let place = shot.place(1, 1, Vec2::ZERO, size).unwrap();
        let b = bounds(&shot.figure(1, size).unwrap()).unwrap().map(|v| v as u32);
        let mut i = place.clone();
        for (x, y, q) in i.enumerate_pixels_mut() {
            // black hair above, gold below; both reach out to the right, and a stain that belongs to nobody
            let gold = y > (b[1] + b[3]) / 2;
            let out = x < b[2] + 7;
            if x >= b[0] && x < b[2] || out && x >= b[2] && (y / 6) % 4 == 0 {
                q.0 = if gold { [215, 170, 50] } else { [22, 18, 26] };
            } else if out && x >= b[2] && (y / 6) % 4 == 2 {
                q.0 = [q[0].saturating_sub(60), q[1].saturating_sub(60), q[2].saturating_sub(60)];
            }
        }
        let c = p.cel(&shot, 0, i).unwrap();
        let at = |y: u32| c.alpha.get_pixel(b[2] + 5, y)[0];
        let rows = |k: u32, from: u32, to: u32| (from..to).filter(|y| (y / 6) % 4 == k && (y % 6 == 2 || y % 6 == 3)).map(at).collect::<Vec<_>>();
        let half = (b[1] + b[3]) / 2;
        for (from, to) in [(b[1] + 30, half - 30), (half + 30, b[3] - 30)] {
            assert!(rows(0, from, to).iter().all(|a| *a > 160) && rows(2, from, to).iter().all(|a| *a < 60), "{:?} {:?}", rows(0, from, to), rows(2, from, to));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn one_painting_serves_all_pictures() {
        let dir = folder("paint");
        let truth = made_up(&dir, 17, false);
        // the place alone, larger than the guide
        let mut shot = Shot::open(&dir, None).unwrap();
        let size = (832, 464);
        let place = |k: usize| fit(&image::open(file(&dir.join("place"), k)).unwrap().to_rgb8(), size);
        let e = shot.paint_place(vec![(1, place(1))], (1, 17)).unwrap_err().to_string();
        assert!(e.contains("Paint") && e.contains("0017.png") && e.contains("\"17\""), "{e}");
        shot.paint_place(vec![(1, place(1)), (17, place(17))], (1, 17)).unwrap();
        for k in [1, 5, 9, 17] {
            let (a, b) = (shot.place(k, k, Vec2::ZERO, size).unwrap(), place(k));
            let off: Vec<u8> = a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| a.abs_diff(*b)).collect();
            assert!(*off.iter().max().unwrap() < 12 && off.iter().map(|v| *v as f32).sum::<f32>() / (off.len() as f32) < 0.8, "picture {k}: {:?}", off.iter().max());
        }
        assert!(truth(1, size).dimensions() == size);
        // a camera that travels
        let text = std::fs::read_to_string(dir.join("camera.json")).unwrap().replacen("\"position\":[0.0,0.0,0.0]", "\"position\":[1.0,0.0,0.0]", 1);
        std::fs::write(dir.join("camera.json"), text).unwrap();
        let e = Shot::open(&dir, None).unwrap().paint_place(vec![(1, place(1))], (1, 3)).unwrap_err().to_string();
        assert!(e.contains("travels 1.00 m"), "{e}");
        std::fs::remove_dir_all(dir).unwrap();
    }
    /// For a real shot: GENGA_GUIDE=folder GENGA_PLACE=folder with all paintings, GENGA_SHOTS=folder for pictures.
    #[test]
    #[ignore]
    fn carried_like_a_real_shot() {
        let (Ok(guide), Ok(place), Ok(to)) = (std::env::var("GENGA_GUIDE"), std::env::var("GENGA_PLACE"), std::env::var("GENGA_SHOTS")) else { return };
        let mut shot = Shot::open(Path::new(&guide), None).unwrap();
        let pic = |k: usize| image::open(file(Path::new(&place), k)).unwrap().to_rgb8();
        shot.paint_place(vec![(73, pic(73)), (97, pic(97))], (73, 97)).unwrap();
        for k in [73, 79, 85, 91, 97] {
            let (a, b) = (shot.turned(k, (1664, 928)), pic(k));
            let off: Vec<u8> = a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| a.abs_diff(*b)).collect();
            println!("picture {k}: mean {:.2}, more than 24 apart {:.3} %", off.iter().map(|v| *v as f32).sum::<f32>() / off.len() as f32, off.iter().filter(|v| **v > 24).count() as f32 * 100.0 / off.len() as f32);
            a.save(Path::new(&to).join(format!("carried{k}.png"))).unwrap();
        }
    }
    /// Lay recorded drawings back: GENGA_GUIDE, GENGA_PLACE and GENGA_SHOTS as above, GENGA_DRAWN=folder with drawings
    /// 0000.png ... and window.json {numbers, hold, size, windows}.
    #[test]
    #[ignore]
    fn laid_back_like_a_real_shot() {
        let (Ok(guide), Ok(place), Ok(to), Ok(drawn)) = (std::env::var("GENGA_GUIDE"), std::env::var("GENGA_PLACE"), std::env::var("GENGA_SHOTS"), std::env::var("GENGA_DRAWN")) else { return };
        let shot = Shot::open(Path::new(&guide), Some(Path::new(&place))).unwrap();
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(Path::new(&drawn).join("window.json")).unwrap()).unwrap();
        let n = |v: &serde_json::Value| v.as_f64().unwrap();
        let numbers: Vec<usize> = v["numbers"].as_array().unwrap().iter().map(|x| n(x) as usize).collect();
        let repeat = n(&v["hold"]) as usize;
        let mut p = Piece::plan(&shot, &numbers, repeat, (1664, 928), 9600.0).unwrap();
        println!("own window {:?} {:?}, recorded {} {:?}, shifts {:?}", p.size, p.windows[0], v["size"], v["windows"][0], numbers.windows(2).map(|w| shot.shift(w[0], (w[0] + w[1]) / 2, (1664, 928)).unwrap()).collect::<Vec<_>>());
        p.size = (n(&v["size"][0]) as u32, n(&v["size"][1]) as u32);
        p.windows = v["windows"].as_array().unwrap().iter().map(|w| std::array::from_fn(|i| n(&w[i]) as f32)).collect();
        let d: Vec<RgbImage> = (0..numbers.len()).map(|i| image::open(Path::new(&drawn).join(format!("{:04}.png", i * repeat))).unwrap().to_rgb8()).collect();
        println!("crisp {:?}", p.crispness(&shot, &d).unwrap());
        for k in numbers[0]..=*numbers.last().unwrap() {
            let t = std::time::Instant::now();
            // GENGA_CRISP: a folder with larger versions of the same drawings
            let j = p.drawing(k);
            let large = std::env::var("GENGA_CRISP").ok().and_then(|f| image::open(Path::new(&f).join(format!("{:04}.png", j * repeat))).ok()).map(|i| i.to_rgb8());
            let c = p.cel(&shot, j, p.film(j, large.as_ref().unwrap_or(&d[j]))).unwrap();
            let i = p.lay(&shot, &c, k).unwrap();
            if k == numbers[1] { println!("one picture: {:?}", t.elapsed()) }
            i.save(Path::new(&to).join(format!("laid{k:04}.png"))).unwrap();
            if c.i > 0 && numbers.contains(&k) { c.alpha.save(Path::new(&to).join(format!("alpha{k:04}.png"))).unwrap() }
        }
    }
    /// What the model would read for a real shot: GENGA_GUIDE, GENGA_PLACE and GENGA_SHOTS as above,
    /// GENGA_KEYS="1=a.png 27=b.png".
    #[test]
    #[ignore]
    fn written_for_a_real_shot() {
        let (Ok(guide), Ok(place), Ok(to), Ok(keys)) = (std::env::var("GENGA_GUIDE"), std::env::var("GENGA_PLACE"), std::env::var("GENGA_SHOTS"), std::env::var("GENGA_KEYS")) else { return };
        let shot = Shot::open(Path::new(&guide), Some(Path::new(&place))).unwrap();
        let full = (1664, shot.height(1664));
        let keys: Vec<(usize, RgbImage)> = keys.split(' ').map(|k| k.split_once('=').unwrap()).map(|(k, f)| (k.parse().unwrap(), fit(&image::open(f).unwrap().to_rgb8(), full))).collect();
        let at: Vec<usize> = keys.iter().map(|k| k.0).collect();
        let n = drawings(1, shot.pictures, &at, shot.hold()).unwrap();
        println!("{} drawings {n:?}", n.len());
        for (a, b) in pieces(&n, &at, REPEAT).unwrap() {
            let p = Piece::plan(&shot, &n[a..=b], REPEAT, full, 9600.0).unwrap();
            println!("{:?} window {:?}, {:.2} to {:.2} pixels of the picture for one drawn", p.numbers, p.size, (p.windows[0][2] - p.windows[0][0]) / p.size.0 as f32, (p.windows[b - a][2] - p.windows[b - a][0]) / p.size.0 as f32);
            p.write(&shot, &keys, &Path::new(&to).join(format!("piece{:03}", n[a]))).unwrap();
        }
    }
    #[test]
    fn a_bad_guide_says_why() {
        let dir = folder("bad");
        let e = |d: &Path| Shot::open(d, None).unwrap_err().to_string();
        assert!(e(&dir).contains("film.guides"));
        _ = made_up(&dir, 5, false);
        Shot::open(&dir, None).unwrap().check(1, 5).unwrap();
        std::fs::remove_file(file(&dir.join("place"), 3)).unwrap();
        let s = Shot::open(&dir, None).unwrap();
        assert!(s.check(1, 5).unwrap_err().to_string().contains("0003.png") && s.check(4, 5).is_ok());
        std::fs::remove_dir_all(dir.join("mask_Block")).unwrap();
        assert!(e(&dir).contains("mask"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
