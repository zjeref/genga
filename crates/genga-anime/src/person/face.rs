use super::{Eye, Features, Soup, View, find, find::is_tone, join::{color}, soup::Tri, view::lab};
use image::{Rgba, RgbaImage};
use genga_core::*;
use genga_geo::{decimate, repair, topo::Union};
use rayon::prelude::*;
use std::{collections::HashMap, f32::consts::{PI, TAU}, sync::atomic::{AtomicUsize, Ordering::Relaxed}};

/// Pixels per side of the picture for eyes and mouth.
pub const TILE: u32 = 512;
const EYE: f32 = 224.0;
/// how far the painted ball reaches from the middle of the iris
const REACH: f32 = 1.75;

/// How a face looks: 0 everywhere = as it was painted.
#[derive(Clone, Copy, Debug, Default)]
struct Pose {
    /// upper lids: 1 = closed; lower lids: 1 = where it meets the closed upper one. Left first
    lid: [f32; 2],
    low: [f32; 2],
    /// degrees
    jaw: f32,
    /// parts of the width of the mouth
    wide: f32,
    /// parts of the distance between the eyes: corners up, lips to the front, upper lip up
    lift: f32,
    front: f32,
    lip: f32,
    /// inner and outer end of the brows up
    brow: [f32; 2],
    /// degrees to the left of the figure, up
    look: [f32; 2],
}
/// The shape keys, named as in VRM and on the built figures.
pub const KEYS: [&str; 17] = ["happy", "angry", "sad", "relaxed", "surprised", "aa", "ih", "ou", "ee", "oh", "blink", "blinkLeft", "blinkRight", "lookUp", "lookDown", "lookLeft", "lookRight"];
fn pose(key: &str) -> Pose {
    let p = Pose::default();
    match key {
        "happy" => Pose { lid: [0.10; 2], low: [2.0; 2], jaw: 2.5, wide: 0.16, lift: 0.085, lip: 0.02, brow: [0.03, 0.05], ..p },
        "angry" => Pose { lid: [0.18; 2], low: [0.7; 2], wide: -0.06, lift: -0.03, brow: [-0.085, 0.03], ..p },
        "sad" => Pose { lid: [0.26; 2], wide: -0.05, lift: -0.075, brow: [0.085, -0.035], ..p },
        "relaxed" => Pose { lid: [0.36; 2], low: [0.8; 2], wide: 0.06, lift: 0.04, brow: [0.02, 0.0], ..p },
        "surprised" => Pose { lid: [-0.16; 2], low: [-0.4; 2], jaw: 9.0, wide: -0.20, front: 0.02, brow: [0.10, 0.10], ..p },
        "aa" => Pose { jaw: 15.0, wide: -0.03, lip: 0.01, ..p },
        "ih" => Pose { jaw: 5.0, wide: 0.07, lip: 0.025, ..p },
        "ou" => Pose { jaw: 5.5, wide: -0.36, front: 0.06, ..p },
        "ee" => Pose { jaw: 3.5, wide: 0.15, lift: 0.02, lip: 0.03, ..p },
        "oh" => Pose { jaw: 10.5, wide: -0.27, front: 0.045, ..p },
        "blink" => Pose { lid: [1.0; 2], low: [1.0; 2], ..p },
        "blinkLeft" => Pose { lid: [1.0, 0.0], low: [1.0, 0.0], ..p },
        "blinkRight" => Pose { lid: [0.0, 1.0], low: [0.0, 1.0], ..p },
        "lookUp" => Pose { look: [0.0, 14.0], lid: [-0.05; 2], ..p },
        "lookDown" => Pose { look: [0.0, -14.0], lid: [0.22; 2], ..p },
        "lookLeft" => Pose { look: [20.0, 0.0], ..p },
        "lookRight" => Pose { look: [-20.0, 0.0], ..p },
        _ => p,
    }
}

/// What a vertex is part of, which decides how it moves.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Skin,
    /// edge of the lips: true = the upper one
    Lip(bool),
    /// goes with another vertex, moved by this in the front view; for lids to the middle of the ball instead
    With(u32, Vec3),
    Lid(usize, u32),
    Ball(usize),
    /// share of the movement of the jaw
    Jaw(f32),
}

/// A head that can look, blink and speak.
pub struct Face {
    /// in the space of the old mesh, with shape keys; faces of eyes and mouth have the slot after the last old one
    pub mesh: Mesh,
    /// the picture of that slot, and how rough it is
    pub tile: RgbaImage,
    pub rough: RgbaImage,
    pub found: Features,
    /// middle and radius of both eyeballs in the world, the left one first, and where they look
    pub eyes: [(Vec3, f32, Vec3); 2],
    pub triangles: usize,
    /// number of the new slot
    pub tile_slot: usize,
}

struct Ball {
    c: Vec3,
    /// of the ball, and of the inside of the lids
    r: f32,
    lid: f32,
    /// direction of the iris
    to: Vec3,
}

struct Work<'a> {
    /// the head without the hair that hangs into the face
    v: &'a View,
    f: &'a Features,
    /// y of the skin per pixel, without gaps and small bumps
    soft: Vec<f32>,
    balls: Vec<Ball>,
    /// distance between the eyes: the measure of everything
    a: f32,
    /// middle and half width of the mouth
    mid: Vec2,
    half: f32,
    /// y of the face at the middle of the mouth and at its corners, and the hinge of the jaw
    front: f32,
    corner: f32,
    hinge: Vec3,
    /// lowest place of the chin, y there and y of the neck below
    chin: Vec2,
    neck: f32,
    /// how much skin around the eyes is made anew, 1 = the most
    margin: f32,
    /// cuts that did not close
    torn: AtomicUsize,
}
/// A round piece of skin around an eye or the mouth, which is made anew.
#[derive(Clone, Copy)]
struct Oval {
    c: Vec2,
    /// half of its width, to +X
    x: Vec2,
    up: f32,
    low: f32,
    /// where it lies in the picture: left, top, right, bottom
    rect: [f32; 4],
}
impl Oval {
    fn axes(&self) -> (Vec2, Vec2) {
        let d = self.x.normalize();
        (d, d.perp())
    }
    fn unit(&self, p: Vec2) -> Vec2 {
        let ((x, n), d) = (self.axes(), p - self.c);
        let h = d.dot(n);
        vec2(d.dot(x) / self.x.length(), h / if h > 0.0 { self.up } else { self.low })
    }
    /// About how far outside, in metres; below 0 inside.
    fn outside(&self, p: Vec2) -> f32 {
        (self.unit(p).length() - 1.0) * self.up.min(self.low)
    }
    fn at(&self, angle: f32) -> Vec2 {
        let s = angle.sin();
        self.c + self.x * angle.cos() + self.axes().1 * s * if s > 0.0 { self.up } else { self.low }
    }
    /// how much of the front view the picture of it shows
    fn span(&self) -> Vec2 {
        vec2(self.x.length(), self.up.max(self.low)) * 1.12
    }
    fn uv(&self, p: Vec2) -> Vec2 {
        let ((x, n), d, [l, t, r, b]) = (self.axes(), p - self.c, self.rect);
        let q = vec2(d.dot(x), d.dot(n)) / self.span();
        vec2(lerp(l, r, (0.5 + 0.5 * q.x).clamp(0.0, 1.0)), TILE as f32 - lerp(b, t, (0.5 + 0.5 * q.y).clamp(0.0, 1.0))) / TILE as f32
    }
    fn paint(&self, tile: &mut RgbaImage, f: impl Fn(Vec2) -> Vec3) {
        let ((x, n), size, [l, t, r, b]) = (self.axes(), self.span(), self.rect);
        for j in t as u32..b as u32 {
            for i in l as u32..r as u32 {
                let q = vec2((i as f32 + 0.5 - l) / (r - l), (j as f32 + 0.5 - t) / (b - t)) * 2.0 - 1.0;
                let c = f(self.c + x * q.x * size.x - n * q.y * size.y);
                tile.put_pixel(i, j, rgba(c));
            }
        }
    }
}
fn rgba(c: Vec3) -> Rgba<u8> {
    let [r, g, b] = c.to_array().map(|v| v.round().clamp(0.0, 255.0) as u8);
    Rgba([r, g, b, 255])
}
fn vec(c: [u8; 3]) -> Vec3 {
    Vec3::from(c.map(|v| v as f32))
}

fn flat(p: Vec3) -> Vec2 {
    vec2(p.x, p.z)
}
fn step(a: f32, b: f32, x: f32) -> f32 {
    smoothstep(a, b, x)
}

/// `to`: from the space of the mesh to the world; `pic`: the colours of its material; `from`: height where the
/// head begins; `known`: places of eyes and mouth when they were found before; `faces`: triangles in the end, about.
pub fn face(m: &Mesh, to: Affine3A, pic: &RgbaImage, from: f32, known: Option<Features>, faces: Option<usize>) -> Result<Face> {
    // large eyes close to a nose or a helmet have less skin around them that can be made anew: the first cut that closes
    // cleanly, or else the best one
    let mut best: Option<(usize, Face)> = None;
    let mut why = None;
    for margin in [1.0, 0.6, 0.35] {
        match made(m, to, pic, from, known.clone(), faces, margin) {
            Ok((0, f)) => return Ok(f),
            Ok((n, f)) => if best.as_ref().is_none_or(|b| b.0 > n) { best = Some((n, f)) },
            Err(e) if e.to_string().contains(UNCLEAN) => { why.get_or_insert(e); }
            Err(e) => return Err(e),
        }
    }
    best.map(|b| b.1).ok_or_else(|| why.unwrap_or_else(|| Error::invalid(UNCLEAN)))
}
const UNCLEAN: &str = "could not be cut out cleanly";
/// `margin`: 1 = as much skin around the eyes as they need at best. Also gives the number of cuts that did not close.
fn made(m: &Mesh, to: Affine3A, pic: &RgbaImage, from: f32, known: Option<Features>, faces: Option<usize>, margin: f32) -> Result<(usize, Face)> {
    // a head that is a shell with two walls: the inner one pokes through and would be cut open as well
    let (bare, gone) = repair::drop_hidden(m);
    let m = if gone > 0 && bare.face_count() * 5 < m.face_count() * 4 { &bare } else { m };
    let whole = Soup::new(m, to);
    let new = m.materials.len().max(whole.f.iter().map(|f| f.mat as usize + 1).max().unwrap_or(0)) as u32;
    let seen = View::new(&whole, pic, from, 700);
    let found = match known {
        Some(f) => f,
        None => find(&seen)?,
    };
    let f = &found;
    let a = f.eyes[0].center().distance(f.eyes[1].center());
    if f.mouth.len() < 3 || !(a > 0.0 && a.is_finite()) {
        return Err(Error::invalid("a face needs two eyes at different places and a mouth of at least 3 points"));
    }
    // hair that hangs into the face does not belong to it
    let mut mask = hair(&seen, f, a);
    // brows and a beard are dark as well but lie on the skin
    let known: Vec<bool> = mask.iter().zip(&seen.y).map(|(m, y)| *m < 0.5 && y.is_finite()).collect();
    let (base, close) = filled(&seen.y, &known, seen.w, seen.h, (0.10 * a / seen.px) as usize);
    mask.iter_mut().zip(&close).zip(base.iter().zip(&seen.y)).for_each(|((m, c), (b, y))| if *c > 0.15 && (b - y).abs() < 0.04 * a { *m = 0.0 });
    let strand = |c: Vec3, look: Vec3| match seen.index(flat(c)) {
        Some(i) if c.y < seen.y[i] + 0.05 * a => mask[i] > 0.5,
        _ => { let e = (look - f.skin).abs(); e.x > 26.0 || e.y + e.z > 30.0 }
    };
    let mid_of = |s: &Soup, t: &Tri| (s.p[t.v[0] as usize] + s.p[t.v[1] as usize] + s.p[t.v[2] as usize]) / 3.0;
    let mut bald = whole.clone();
    bald.f.retain(|t| { let c = mid_of(&whole, t); c.z < from || !strand(c, color(t, pic)) });
    // the same frame as `seen`: its corners stay in it
    let mut v = View::like(&seen, &bald, pic, 1);
    let mut fine = View::like(&seen, &bald, pic, 2);
    // where nothing is behind the hair one looks through to the back of the head
    for (v, k) in [(&mut v, 1), (&mut fine, 2)] {
        let w = v.w;
        v.y.par_iter_mut().enumerate().for_each(|(i, y)| if (*y - base[i / w / k * seen.w + i % w / k]).abs() > 0.15 * a && mask[i / w / k * seen.w + i % w / k] > 0.5 { *y = f32::INFINITY });
    }
    let (l, r) = (f.mouth[0], f.mouth[f.mouth.len() - 1]);
    let mid = f.mouth[f.mouth.len() / 2];
    let front = v.depth(mid).ok_or_else(|| Error::invalid("there is no surface where the mouth should be"))?;
    let eye_z = (f.eyes[0].center().y + f.eyes[1].center().y) * 0.5;
    let known: Vec<bool> = v.y.iter().map(|y| y.is_finite()).collect();
    // narrow dents and gaps are bridged
    let n = (0.06 * a / v.px).ceil() as usize;
    let soft = run(&run(&filled(&v.y, &known, v.w, v.h, 1).0, v.w, v.h, n, f32::min), v.w, v.h, n, f32::max);
    let soft = mean(&soft, v.w, v.h, (0.028 * a / v.px).ceil() as usize);
    // colours from the bottom of a gap are none of the skin
    let w = fine.w;
    fine.y.par_iter_mut().enumerate().for_each(|(i, y)| if *y - soft[i / w / 2 * v.w + i % w / 2] > 0.05 * a { *y = f32::INFINITY });
    let mut w = Work { v: &v, f, soft, balls: vec![], a, mid: vec2((l.x + r.x) * 0.5, mid.y), half: (r.x - l.x) * 0.5, front, corner: front, hinge: vec3(mid.x, front + 1.25 * a, lerp(mid.y, eye_z, 0.40)), chin: mid, neck: front, margin, torn: AtomicUsize::new(0) };
    w.corner = w.deep(l).max(w.deep(r)).max(front);
    // the chin ends where the surface jumps back to the neck
    let mut z = mid.y;
    while let Some(y) = v.depth(vec2(mid.x, z)).filter(|y| *y < front + 0.42 * a) {
        w.chin = vec2(y, z);
        z -= v.px;
        if mid.y - z > 1.6 * a {
            break;
        }
    }
    w.neck = v.depth(vec2(mid.x, w.chin.y - 0.12 * a)).unwrap_or(front + 0.8 * a).max(w.chin.x + 0.2 * a);

    // fewer faces first, then smaller ones around what moves
    let mut s = match faces.filter(|n| *n < whole.f.len() + EXTRA) {
        Some(n) => Soup::new(&decimate::collapse(m, n.saturating_sub(EXTRA).max(200) as f32 / whole.f.len() as f32), to),
        None => whole,
    };
    let ovals = [w.around_eye(0), w.around_eye(1), Oval { c: w.mid, x: Vec2::X * (w.half + 0.20 * a), up: 0.19 * a, low: 0.25 * a, rect: [4.0, 392.0, 304.0, 508.0] }];
    s.refine(|p| {
        let d = ovals.iter().map(|o| o.outside(flat(p))).fold(f32::MAX, f32::min);
        (d < 0.40 * a && w.on_skin(p, 0.10)).then(|| lerp(0.13, 0.26, step(0.0, 0.40 * a, d)) * a)
    });
    let mut kind: HashMap<u32, Kind> = HashMap::new();
    let mut tile = RgbaImage::from_pixel(TILE, TILE, Rgba([60, 18, 20, 255]));
    let is_hair = |s: &Soup, t: &Tri| t.mat != new && strand(mid_of(s, t), color(t, pic));
    for k in 0..2 {
        eye(&mut s, &mut w, &mut kind, k, new, &mut tile, &ovals[k], &fine, &is_hair)?;
    }
    mouth(&mut s, &w, &mut kind, new, &mut tile, &ovals[2], &fine, &is_hair)?;
    swatches(&mut tile);
    (0..3).for_each(|k| behind(&mut s, &w, &ovals, k, new));
    let mut kinds = vec![Kind::Skin; s.p.len()];
    kind.into_iter().for_each(|(i, k)| kinds[i as usize] = k);
    let free = free(&s, &w, new, &is_hair);
    let keys: Vec<Vec<Vec3>> = KEYS.par_iter().map(|k| w.posed(&s.p, &kinds, &free, &pose(k))).collect();
    let back = to.inverse();
    let old = s.tidy();
    let mut mesh = s.mesh(back)?;
    mesh.materials = m.materials.clone();
    let basis = ShapeKey { name: "Basis".into(), positions: mesh.positions.clone() };
    mesh.shape_keys = std::iter::once(basis)
        .chain(KEYS.iter().zip(keys).map(|(n, p)| ShapeKey { name: (*n).into(), positions: p.iter().zip(&old).filter(|x| *x.1 != u32::MAX).map(|(p, _)| back.transform_point3(*p)).collect() }))
        .collect();
    let eyes = [0, 1].map(|k| (w.balls[k].c, w.balls[k].r, w.balls[k].to));
    let triangles = s.f.len();
    let rough = RgbaImage::from_fn(TILE, TILE, |_, y| if (y as f32) < EYE { Rgba([52, 52, 52, 255]) } else { Rgba([140, 140, 140, 255]) });
    Ok((w.torn.into_inner(), Face { mesh, tile, rough, found: f.clone(), eyes, triangles, tile_slot: new as usize }))
}
/// about how many triangles eyes, lids and the mouth add
pub const EXTRA: usize = 1850;

/// How much every vertex goes with the face: 1 = skin that hangs together with lids and lips, 0 = hair and
/// everything else.
fn free(s: &Soup, w: &Work, new: u32, is_hair: &impl Fn(&Soup, &Tri) -> bool) -> Vec<f32> {
    let hair: Vec<bool> = s.f.iter().map(|t| is_hair(s, t)).collect();
    let mut g = Union::new(s.p.len());
    let mut start = None;
    for (t, h) in s.f.iter().zip(&hair) {
        if !h {
            g.join(t.v[0], t.v[1]);
            g.join(t.v[1], t.v[2]);
        }
        if t.mat == new {
            start = Some(t.v[0]);
        }
    }
    // lids, balls and mouth are new pieces: all that hangs on any of them
    let mut own = std::collections::HashSet::new();
    s.f.iter().filter(|t| t.mat == new).for_each(|t| { own.insert(g.find(t.v[0])); });
    if start.is_none() {
        return vec![1.0; s.p.len()];
    }
    let mut at: Vec<f32> = (0..s.p.len() as u32).map(|v| own.contains(&g.find(v)) as u8 as f32).collect();
    s.p.iter().zip(&mut at).filter(|(p, _)| (p.y - w.deep(flat(**p))).abs() < 0.07 * w.a).for_each(|(_, a)| *a = 1.0);
    let mut fixed = vec![false; s.p.len()];
    s.f.iter().zip(&hair).filter(|x| *x.1).for_each(|(t, _)| t.v.iter().for_each(|v| { at[*v as usize] = 0.0; fixed[*v as usize] = true }));
    let mut lid = vec![false; s.p.len()];
    s.f.iter().filter(|t| t.mat == new).for_each(|t| t.v.iter().for_each(|v| { lid[*v as usize] = true; at[*v as usize] = 1.0 }));
    for _ in 0..3 {
        let mut sum = vec![(0.0f32, 0.0f32); at.len()];
        for t in &s.f {
            for k in 0..3 {
                let (x, y) = (t.v[k] as usize, t.v[(k + 1) % 3] as usize);
                sum[x] = (sum[x].0 + at[y], sum[x].1 + 1.0);
                sum[y] = (sum[y].0 + at[x], sum[y].1 + 1.0);
            }
        }
        for i in 0..at.len() {
            if !fixed[i] && !lid[i] && at[i] > 0.0 {
                at[i] = 0.5 * at[i] + 0.5 * sum[i].0 / sum[i].1.max(1.0);
            }
        }
    }
    at
}

/// Where hair hangs over the face: neither skin nor eye nor mouth, and wider than a brow.
fn hair(v: &View, f: &Features, a: f32) -> Vec<f32> {
    let m: Vec<f32> = (0..v.w * v.h)
        .into_par_iter()
        .map(|i| {
            let p = v.place((i % v.w) as f32, (i / v.w) as f32);
            let e = (v.lab[i] - f.skin).abs();
            let other = v.y[i].is_infinite() || e.x > 26.0 || e.y + e.z > 30.0;
            let own = f.eyes.iter().any(|e| e.outside(p) < 0.10 * e.width()) || f.mouth.iter().any(|q| q.distance(p) < 0.22 * a);
            (other && !own) as u8 as f32
        })
        .collect();
    let n = (0.045 * a / v.px).ceil() as usize;
    run(&run(&m, v.w, v.h, n, f32::min), v.w, v.h, n, f32::max)
}
/// Depth without gaps: what is not known is the mean of what is known around it. Also gives the share of known
/// places within `n` pixels.
fn filled(y: &[f32], known: &[bool], w: usize, h: usize, n: usize) -> (Vec<f32>, Vec<f32>) {
    let on: Vec<f32> = known.iter().map(|k| *k as u8 as f32).collect();
    let mut out: Vec<f32> = y.iter().zip(known).map(|(y, k)| if *k { *y } else { 0.0 }).collect();
    let sure = out.clone();
    let mut left: Vec<usize> = (0..y.len()).filter(|i| !known[*i]).collect();
    let mut r = 2;
    while !left.is_empty() && r < 2 * w.max(h) {
        let (sum, many) = (mean(&sure, w, h, r), mean(&on, w, h, r));
        left.retain(|i| { let ok = many[*i] > 0.04; if ok { out[*i] = sum[*i] / many[*i] } !ok });
        r *= 2;
    }
    (out, mean(&on, w, h, n))
}
fn run(m: &[f32], w: usize, h: usize, n: usize, f: fn(f32, f32) -> f32) -> Vec<f32> {
    let row: Vec<f32> = (0..w * h).into_par_iter().map(|i| { let (x, y) = (i % w, i / w); m[y * w + x.saturating_sub(n)..=y * w + (x + n).min(w - 1)].iter().copied().reduce(f).unwrap_or(0.0) }).collect();
    (0..w * h).into_par_iter().map(|i| { let (x, y) = (i % w, i / w); (y.saturating_sub(n)..=(y + n).min(h - 1)).map(|y| row[y * w + x]).reduce(f).unwrap_or(0.0) }).collect()
}
/// The mean over a box of 2n + 1 pixels.
fn mean(m: &[f32], w: usize, h: usize, n: usize) -> Vec<f32> {
    let mut sum = vec![0.0f64; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0.0;
        for x in 0..w {
            row += m[y * w + x] as f64;
            sum[(y + 1) * (w + 1) + x + 1] = sum[y * (w + 1) + x + 1] + row;
        }
    }
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let (x0, y0, x1, y1) = (x.saturating_sub(n), y.saturating_sub(n), (x + n + 1).min(w), (y + n + 1).min(h));
            let at = |x: usize, y: usize| sum[y * (w + 1) + x];
            ((at(x1, y1) + at(x0, y0) - at(x1, y0) - at(x0, y1)) / ((x1 - x0) * (y1 - y0)) as f64) as f32
        })
        .collect()
}

impl Work<'_> {
    /// The place of the line between the lips above or below `x`, and how far x is from the middle: 1 = corner.
    fn lip(&self, x: f32) -> (Vec2, f32) {
        let m = &self.f.mouth;
        let (l, r) = (m[0], m[m.len() - 1]);
        let mid = (l.x + r.x) * 0.5;
        let half = ((r.x - l.x) * 0.5).max(1e-5);
        let c = x.clamp(l.x, r.x);
        let k = m.windows(2).find(|w| c <= w[1].x).unwrap_or(&m[m.len() - 2..]);
        let t = ((c - k[0].x) / (k[1].x - k[0].x).max(1e-6)).clamp(0.0, 1.0);
        (vec2(c, lerp(k[0].y, k[1].y, t)), (x - mid) / half)
    }
    /// y of the skin at a place.
    fn deep(&self, p: Vec2) -> f32 {
        let q = self.v.pixel(p).clamp(Vec2::ZERO, vec2(self.v.w as f32 - 1.001, self.v.h as f32 - 1.001));
        let i = q.y as usize * self.v.w + q.x as usize;
        let (u, w) = (q.x.fract(), q.y.fract());
        lerp(lerp(self.soft[i], self.soft[i + 1], u), lerp(self.soft[i + self.v.w], self.soft[i + self.v.w + 1], u), w)
    }
    fn on_skin(&self, p: Vec3, far: f32) -> bool {
        let d = (p.y - self.deep(flat(p))) / self.a;
        d > -0.12 && d < far && p.y < self.front + 0.75 * self.a
    }
    fn around_eye(&self, k: usize) -> Oval {
        let e = &self.f.eyes[k];
        let (w, d) = (e.width(), e.outer - e.inner);
        let d = if d.x < 0.0 { -d } else { d };
        let top = 8.0 + EYE;
        let left = 4.0 + 252.0 * k as f32;
        // to the nose only as far as the skin is not steep: a thick nose stands right beside the eye
        let (all, to) = (0.24 * self.margin, (e.inner - e.outer) / w);
        let steep = |t: f32, h: f32| {
            let q = e.inner + (to * t + to.perp() * h) * w;
            self.v.depth(q).zip(self.v.depth(q + to * 0.05 * w)).is_none_or(|(a, b)| (a - b).abs() > 1.7 * 0.05 * w)
        };
        let less = (0..12).map(|i| i as f32 * 0.02).find(|t| (-2..=2).filter(|h| steep(*t, *h as f32 * 0.07)).count() > 1).map_or(0.0, |t| (all - t.max(0.05)).max(0.0) * 0.5);
        Oval { c: e.center() + d.perp() / w * (e.up - e.low) * 0.5 - to * less * w, x: d * (0.5 + all - less), up: (e.up + e.low) * 0.5 + 0.30 * self.margin * w, low: (e.up + e.low) * 0.5 + 0.24 * self.margin * w, rect: [left, top, left + 244.0, top + 152.0] }
    }
    /// y of what one sees at a place: skin, or the closed lid over an eyeball.
    fn surface(&self, p: Vec2) -> Option<f32> {
        let mut y = Some(self.deep(p));
        for (b, e) in self.balls.iter().zip(&self.f.eyes) {
            let d = (p - flat(b.c)).length_squared();
            if d < b.lid * b.lid {
                let shell = b.c.y - (b.lid * b.lid - d).sqrt();
                y = Some(if e.outside(p) < 0.0 { shell } else { y.map_or(shell, |y| y.min(shell)) });
            }
        }
        y
    }
    /// Along the surface to another place in the front view.
    fn slide(&self, p: Vec3, d: Vec2) -> Vec3 {
        if d == Vec2::ZERO {
            return Vec3::ZERO;
        }
        let dy = self.surface(flat(p) + d).zip(self.surface(flat(p))).map_or(0.0, |(a, b)| (a - b).clamp(-0.12 * self.a, 0.12 * self.a));
        vec3(d.x, dy, d.y)
    }
    fn swing(&self, p: Vec3, degrees: f32) -> Vec3 {
        self.hinge + Quat::from_rotation_x(degrees.to_radians()) * (p - self.hinge) - p
    }
    /// How much a place goes with the jaw. `lip`: on the line between the lips, true = above.
    fn jaw(&self, p: Vec3, lip: Option<bool>) -> f32 {
        let a = self.a;
        let (line, u) = self.lip(p.x);
        let c = u.abs().min(1.0).powi(4);
        // the line runs from the corner of the mouth up to the hinge
        let corner = self.corner.min(self.hinge.y - 0.1 * a);
        let up = (self.hinge.z - self.mid.y) * ((p.y - corner) / (self.hinge.y - corner)).clamp(0.0, 1.0);
        let g = line.y + up - p.z;
        let side = match lip { Some(true) => -1.0, Some(false) => 1.0, None => g.signum() };
        let mut w = 0.5 + 0.5 * side * (1.0 - c).max(step(0.0, 0.34 * a, g.abs()));
        w *= 1.0 - step(0.50, 0.95, (p.y - self.front) / (self.hinge.y - self.front));
        // the throat stays
        w *= 1.0 - step(0.0, 0.28 * a, self.chin.y - p.z);
        if p.z < self.chin.y + 0.10 * a {
            w *= 1.0 - step(0.30, 1.0, (p.y - self.chin.x) / (self.neck - self.chin.x));
        }
        w
    }
    fn skin(&self, p: Vec3, lip: Option<bool>, free: f32, o: &Pose) -> Vec3 {
        let (a, q) = (self.a, flat(p));
        let mut d = Vec3::ZERO;
        if free == 0.0 || p.y > self.hinge.y || p.y > self.surface(q).unwrap_or(p.y) + 0.35 * a && p.z > self.chin.y {
            return p;
        }
        if o.jaw != 0.0 {
            d += self.swing(p, o.jaw * self.jaw(p, lip)) * free;
        }
        let (line, u) = self.lip(p.x);
        let far = vec2((u.abs() - 1.0).max(0.0) * self.half / (0.36 * a), (p.z - line.y) / (0.42 * a)).length();
        let m = (1.0 - step(0.0, 1.0, far)) * free;
        if m > 0.0 {
            let k = u.abs().min(1.0);
            let above = match lip { Some(up) => up as u8 as f32, None => step(-0.01 * a, 0.01 * a, p.z - line.y) };
            let by = vec2((line.x - self.mid.x) * o.wide, a * (o.lift * k * k + o.lip * above * (1.0 - k * k * k)));
            d += self.slide(p, by * m) - Vec3::Y * o.front * a * m * (1.0 - 0.6 * k * k);
        }
        for (i, e) in self.f.eyes.iter().enumerate() {
            let t = e.local(q);
            let wide = e.width();
            if t.x <= -0.6 || t.x >= 1.6 {
                continue;
            }
            let (up, low) = (e.upper(t.x), e.lower(t.x));
            // brows
            let h = (t.y - up) / wide;
            let b = step(0.02, 0.24, h) * (1.0 - step(0.62, 1.05, h)) * step(-0.6, 0.0, t.x) * (1.0 - step(1.0, 1.6, t.x)) * free;
            if b > 0.0 && o.brow != [0.0; 2] {
                d += self.slide(p, Vec2::Y * a * b * lerp(o.brow[0], o.brow[1], t.x.clamp(0.0, 1.0)));
            }
            if t.x <= 0.0 || t.x >= 1.0 {
                continue;
            }
            let (open, meet) = (up - low, low + 0.16 * (up - low));
            let by = if t.y > (up + low) * 0.5 {
                // the edge with its lashes keeps its form, the skin above it gives way
                let k = ((t.y - up - 0.05 * wide) / (0.36 * wide)).clamp(0.0, 1.0);
                -o.lid[i] * (up - meet) * (1.0 - k).powf(1.6)
            } else {
                let k = ((low - t.y) / (0.36 * wide)).clamp(0.0, 1.0);
                o.low[i] * 0.16 * open * (1.0 - k).powi(2)
            };
            if by != 0.0 {
                d += self.slide(p, (e.place(vec2(t.x, t.y + by)) - q) * free);
                // never behind the ball
                let (b, n) = (&self.balls[i], p + d);
                let off = (flat(n) - flat(b.c)).length_squared();
                // but the skin behind a gap stays behind it
                let lid = lerp(b.r + 0.0375 * wide, b.lid, ((up - low) / (e.up + e.low)).clamp(0.0, 1.0));
                if free == 1.0 && off < lid * lid && p.y < self.deep(q) + 0.015 * a {
                    d.y += (b.c.y - (lid * lid - off).sqrt() - n.y).min(0.0);
                }
            }
        }
        p + d
    }
    fn posed(&self, all: &[Vec3], kinds: &[Kind], free: &[f32], o: &Pose) -> Vec<Vec3> {
        let first: Vec<Vec3> = all
            .par_iter()
            .zip(kinds)
            .zip(free)
            .map(|((p, k), free)| match k {
                Kind::Skin => self.skin(*p, None, *free, o),
                Kind::Lip(up) => self.skin(*p, Some(*up), 1.0, o),
                Kind::Ball(e) => {
                    let b = &self.balls[*e];
                    let turn = Quat::from_rotation_z(o.look[0].to_radians()) * Quat::from_rotation_x(-o.look[1].to_radians());
                    // behind a shut lid it draws back a little, so that nothing of it shows through
                    b.c + turn * (*p - b.c) + Vec3::Y * 0.12 * b.r * o.lid[*e].clamp(0.0, 1.0)
                }
                Kind::Jaw(s) => *p + self.swing(*p, o.jaw * s),
                _ => *p,
            })
            .collect();
        first
            .iter()
            .zip(all)
            .zip(kinds)
            .map(|((p, old), k)| match k {
                Kind::With(v, by) => first[*v as usize] + *by,
                Kind::Lid(e, v) => {
                    let (c, q) = (self.balls[*e].c, first[*v as usize]);
                    q + (c - q).normalize_or_zero() * old.distance(all[*v as usize])
                }
                _ => *p,
            })
            .collect()
    }
}

/// Takes the skin inside of an oval away. Gives the edge of the hole with rising angle: vertex and angle.
fn hole(s: &mut Soup, w: &Work, o: &Oval, is_hair: &impl Fn(&Soup, &Tri) -> bool) -> Result<Vec<(u32, f32)>> {
    let size = o.up.min(o.low);
    let here = |p: Vec3| w.on_skin(p, 0.12) && o.outside(flat(p)).abs() < 1.2 * size;
    s.cut(here, |p| o.outside(flat(p)), &[]);
    let inside = |s: &Soup, t: &Tri| {
        let c = t.v.iter().map(|v| s.p[*v as usize]).sum::<Vec3>() / 3.0;
        o.outside(flat(c)) < 0.0 && t.v.iter().all(|v| o.outside(flat(s.p[*v as usize])) < 0.004 * size) && w.on_skin(c, 0.45)
    };
    let mut gone: Vec<bool> = s.f.iter().map(|t| inside(s, t)).collect();
    // hair of its own in front of it stays
    let mut g = Union::new(s.p.len());
    s.f.iter().zip(&gone).filter(|x| *x.1).for_each(|(t, _)| { g.join(t.v[0], t.v[1]); g.join(t.v[1], t.v[2]); });
    let mut count: HashMap<u32, (usize, usize)> = HashMap::new();
    for (t, _) in s.f.iter().zip(&gone).filter(|x| *x.1) {
        let c = count.entry(g.find(t.v[0])).or_default();
        let p = t.v.iter().map(|v| s.p[*v as usize]).sum::<Vec3>() / 3.0;
        *c = (c.0 + (p.y < w.deep(flat(p)) - 0.012 * w.a && is_hair(s, t)) as usize, c.1 + 1);
    }
    for (t, gone) in s.f.iter().zip(&mut gone) {
        *gone = *gone && { let c = count[&g.find(t.v[0])]; c.0 * 10 < c.1 * 7 };
    }
    let mut at = gone.iter();
    s.f.retain(|_| !*at.next().unwrap());
    let sides: std::collections::HashSet<[u32; 2]> = s.f.iter().flat_map(|t| [[t.v[0], t.v[1]], [t.v[1], t.v[2]], [t.v[2], t.v[0]]]).collect();
    // what is open along the oval; the model may have holes of its own that cross it
    let near = |v: u32| { let p = s.p[v as usize]; o.outside(flat(p)).abs() < 0.2 * size && w.on_skin(p, 0.15) };
    let mut open: Vec<[u32; 2]> = sides.iter().filter(|e| !sides.contains(&[e[1], e[0]]) && near(e[0]) && near(e[1])).map(|e| [e[1], e[0]]).collect();
    open.sort_unstable();
    let angle = |v: u32| { let q = o.unit(flat(s.p[v as usize])); q.y.atan2(q.x) };
    if let Some(ring) = around(&open, &angle) {
        return Ok(ring);
    }
    w.torn.fetch_add(1, Relaxed);
    let mut ring: Vec<u32> = open.into_iter().flatten().collect();
    ring.sort_unstable();
    ring.dedup();
    let mut out: Vec<(u32, f32)> = ring.into_iter().map(|v| (v, angle(v))).collect();
    // of two layers the front one
    let back = |v: u32| { let p = s.p[v as usize]; p.y - w.deep(flat(p)) };
    let all = out.clone();
    out.retain(|(v, q)| !all.iter().any(|(u, r)| { let d = (q - r).abs(); d.min(TAU - d) < 0.1 && back(*u) < back(*v) - 0.04 * w.a }));
    out.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    let gap = (0..out.len()).map(|i| if i == 0 { out[0].1 + TAU - out[out.len() - 1].1 } else { out[i].1 - out[i - 1].1 }).fold(0.0, f32::max);
    if out.len() < 6 || gap > 1.6 {
        return Err(Error::invalid(format!("the skin around an eye or the mouth {UNCLEAN}; clean the mesh with mesh.repair first")));
    }
    Ok(out)
}
/// The one closed way along open edges that goes once around, with rising angle.
fn around(open: &[[u32; 2]], angle: &impl Fn(u32) -> f32) -> Option<Vec<(u32, f32)>> {
    let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
    open.iter().for_each(|e| next.entry(e[0]).or_default().push(e[1]));
    let turn = |a: u32, b: u32| { let d = angle(b) - angle(a); d - TAU * (d / TAU).round() };
    for e in open {
        let mut path = vec![e[0]];
        while let Some(n) = next.get_mut(&path[path.len() - 1]).and_then(Vec::pop) {
            if let Some(i) = path.iter().position(|v| *v == n) {
                // a loop is closed; what led there goes on
                let mut ring = path.split_off(i);
                let all: f32 = (0..ring.len()).map(|k| turn(ring[k], ring[(k + 1) % ring.len()])).sum();
                if all.abs() > PI {
                    if all < 0.0 {
                        ring.reverse();
                    }
                    let mut at = angle(ring[0]);
                    return Some((0..ring.len()).map(|k| { if k > 0 { at += turn(ring[k - 1], ring[k]) } (ring[k], at) }).collect());
                }
            }
            path.push(n);
        }
    }
    None
}
/// New skin between an inner line and the edge of a hole. `inner`: place for an angle; `rows`: from 0 = there to
/// 1 = the edge. Gives the first row: one vertex per angle.
#[allow(clippy::too_many_arguments)]
fn patch(s: &mut Soup, ring: &[(u32, f32)], o: &Oval, mat: u32, n: usize, rows: &[f32], inner: &impl Fn(f32) -> Vec2, y: &impl Fn(Vec2, f32) -> f32) -> Vec<u32> {
    let weight = s.w[ring[0].0 as usize].clone();
    let angle = |i: usize| i as f32 / n as f32 * TAU;
    let ids: Vec<Vec<u32>> = rows
        .iter()
        .map(|f| (0..n).map(|i| { let p = inner(angle(i)).lerp(o.at(angle(i)), *f); s.vert(vec3(p.x, y(p, *f), p.y), weight.clone()) }).collect())
        .collect();
    let tri = |s: &mut Soup, v: [u32; 3]| {
        let uv = v.map(|v| o.uv(flat(s.p[v as usize])));
        s.f.push(Tri { v, uv, mat });
    };
    for r in 0..rows.len() - 1 {
        for i in 0..n {
            let j = (i + 1) % n;
            let (a, b, c, d) = (ids[r][i], ids[r + 1][i], ids[r + 1][j], ids[r][j]);
            // the shorter diagonal
            let at = |v: u32| s.p[v as usize];
            if at(a).distance(at(c)) < at(b).distance(at(d)) {
                tri(s, [a, b, c]);
                tri(s, [a, c, d]);
            } else {
                tri(s, [a, b, d]);
                tri(s, [b, c, d]);
            }
        }
    }
    // the last row and the edge have different numbers of vertices
    let last = &ids[rows.len() - 1];
    let m = ring.len();
    let turn = |v: f32| v - TAU * (v / TAU).floor();
    let first = (0..m).min_by(|a, b| { let d = |i: usize| { let t = turn(ring[i].1); t.min(TAU - t) }; d(*a).total_cmp(&d(*b)) }).unwrap();
    let start = ring[first].1;
    let zero = { let t = turn(start); if t > PI { t - TAU } else { t } };
    let outer = |k: usize| zero + ring[(first + k) % m].1 - start + if first + k >= m { TAU } else { 0.0 };
    let (mut i, mut k) = (0, 0);
    while i < n || k < m {
        let (a, b) = (last[i % n], ring[(first + k) % m].0);
        if k < m && (i == n || outer(k + 1) < angle(i + 1)) {
            tri(s, [a, b, ring[(first + k + 1) % m].0]);
            k += 1;
        } else {
            tri(s, [a, b, last[(i + 1) % n]]);
            i += 1;
        }
    }
    ids[0].clone()
}

/// Cut one eye open and put a ball behind it.
#[allow(clippy::too_many_arguments)]
fn eye(s: &mut Soup, w: &mut Work, kind: &mut HashMap<u32, Kind>, k: usize, mat: u32, tile: &mut RgbaImage, o: &Oval, fine: &View, is_hair: &impl Fn(&Soup, &Tri) -> bool) -> Result<()> {
    let e: Eye = w.f.eyes[k];
    let wide = e.width();
    let ring = hole(s, w, o, is_hair)?;
    let right = e.outer.x > e.inner.x;
    // the edge of the lids for an angle: 0 = the corner at +X, half a turn over the upper lid to the other one
    let rim = |q: f32| {
        let t = 0.5 + 0.5 * q.cos();
        let t = if right { t } else { 1.0 - t };
        e.place(vec2(t, if q.sin() > 1e-4 { e.upper(t) } else if q.sin() < -1e-4 { e.lower(t) } else { 0.0 }))
    };
    let n = 28;
    // a ball through the edge of the lids
    let r = 0.66 * wide;
    let gap = 0.030 * wide;
    let edge: Vec<Vec3> = (0..n).map(|i| { let p = rim(i as f32 / n as f32 * TAU); vec3(p.x, w.deep(p), p.y) }).collect();
    let mean = edge.iter().sum::<Vec3>() / edge.len() as f32;
    let mut c = mean + Vec3::Y * r * 0.85;
    for _ in 0..200 {
        let d = edge.iter().map(|p| { let q = *p - c; q.normalize_or_zero() * (q.length() - r - gap) }).sum::<Vec3>() / edge.len() as f32;
        c += d;
        // seen from the front it fills the opening
        let m = e.center();
        let q = m + (flat(c) - m).clamp_length_max(0.08 * wide);
        c = vec3(q.x, c.y, q.y);
    }
    let to_iris = { let d = e.iris - flat(c); let d = d.clamp_length_max(0.8 * r); vec3(d.x, -(r * r - d.length_squared()).sqrt(), d.y) / r };
    // a shape key moves in a straight line: a lid that lies close when shut would cut through the ball when half shut
    let half = (0.42 * (e.up + e.low) / r).min(1.0);
    let lid = (2.008 * r / half.cos() - r - gap).clamp(r + gap * 1.25, 1.14 * r);
    let ball = Ball { c, r, lid, to: to_iris };
    // the lids lie on it and run out into the skin around them
    let shell = |p: Vec2| { let d = (p - flat(c)).length(); (d < (r + gap) * 0.98).then(|| c.y - ((r + gap).powi(2) - d * d).sqrt()) };
    let lay = |p: Vec2, f: f32| {
        let skin = w.deep(p);
        shell(p).map_or(skin, |b| lerp(b, skin.min(b), step(0.0, 0.45, f)))
    };
    let row = patch(s, &ring, o, mat, n, &[0.0, 0.16, 0.42, 0.72], &rim, &lay);
    // the edge of the lids turns in
    let weight = s.w[ring[0].0 as usize].clone();
    let inner: Vec<u32> = row.iter().map(|v| {
        let p = s.p[*v as usize];
        let i = s.vert(p + (c - p).normalize_or_zero() * 0.075 * wide, weight.clone());
        kind.insert(i, Kind::Lid(k, *v));
        i
    }).collect();
    for i in 0..n {
        let j = (i + 1) % n;
        let [a, b] = [row[i], row[j]].map(|v| o.uv(flat(s.p[v as usize])));
        s.f.push(Tri { v: [row[i], row[j], inner[j]], uv: [a, b, b], mat });
        s.f.push(Tri { v: [row[i], inner[j], inner[i]], uv: [a, b, a], mat });
    }
    lids(tile, o, &e, fine, w.f.skin);
    // beside a thick nose the new skin ends early: what is left of the painted eye there takes its colour
    let odd = |p: Vec3| fine.index(flat(p)).is_some_and(|i| fine.y[i].is_finite() && fine.lab[i].x > 0.35 * w.f.skin.x && !is_tone(fine.lab[i], w.f.skin));
    let (at, faces) = (&s.p, &mut s.f);
    let early = o.x.length() < (0.49 + 0.24 * w.margin) * wide;
    for t in faces.iter_mut().filter(|t| early && t.mat != mat) {
        let p = t.v.map(|v| at[v as usize]);
        let c = (p[0] + p[1] + p[2]) / 3.0;
        if e.local(flat(c)).x < 0.15 && e.outside(flat(c)) < 0.25 * wide && w.on_skin(c, 0.05) && (odd(c) || p.iter().any(|p| odd(p.lerp(c, 0.3)))) {
            t.uv = p.map(|p| { let q = flat(p); o.uv(o.c + (q - o.c) / o.unit(q).length().max(1.0)) });
            t.mat = mat;
        }
    }
    // the ball: rings around the iris
    let edge = (e.radius / r).clamp(0.05, 1.2).asin();
    let rings = [0.55 * edge, edge, 1.35 * edge, lerp(1.35 * edge, REACH, 0.42), REACH];
    let around = 16;
    let group = s.group(["LeftEye", "RightEye"][k]);
    let turn = Quat::from_rotation_arc(Vec3::NEG_Y, to_iris);
    let uv = |t: f32, q: f32| { let d = 0.5 + 0.485 * t / REACH * Vec2::from_angle(q); vec2((k as f32 * EYE + d.x * EYE) / TILE as f32, 1.0 - (d.y * EYE) / TILE as f32) };
    let mut spot = |s: &mut Soup, t: f32, q: f32| {
        let d = turn * vec3(t.sin() * q.cos(), -t.cos(), -t.sin() * q.sin());
        // beside a thick nose a large ball would come out of the skin
        let mut p = c + d * r;
        let q = flat(p);
        if e.local(q).x < 0.3 && e.outside(q) > 0.05 * wide {
            p.y = p.y.max(w.v.depth(q).unwrap_or(f32::MIN).max(w.deep(q)) + 0.035 * w.a);
        }
        let v = s.vert(p, vec![VertWeight { group, weight: 1.0 }]);
        kind.insert(v, Kind::Ball(k));
        v
    };
    let pole = spot(s, 0.0, 0.0);
    let ids: Vec<Vec<u32>> = rings.iter().map(|t| (0..around).map(|i| spot(s, *t, i as f32 / around as f32 * 2.0 * PI)).collect()).collect();
    let angle = |i: usize| i as f32 / around as f32 * 2.0 * PI;
    for i in 0..around {
        let j = (i + 1) % around;
        s.f.push(Tri { v: [pole, ids[0][j], ids[0][i]], uv: [uv(0.0, 0.0), uv(rings[0], angle(j)), uv(rings[0], angle(i))], mat });
        for q in 1..rings.len() {
            let (a, b, c, d) = (ids[q - 1][i], ids[q - 1][j], ids[q][j], ids[q][i]);
            let u = [uv(rings[q - 1], angle(i)), uv(rings[q - 1], angle(j)), uv(rings[q], angle(j)), uv(rings[q], angle(i))];
            s.f.push(Tri { v: [a, b, c], uv: [u[0], u[1], u[2]], mat });
            s.f.push(Tri { v: [a, c, d], uv: [u[0], u[2], u[3]], mat });
        }
    }
    draw(tile, fine, &e, &ball, turn, k);
    w.balls.push(ball);
    Ok(())
}

/// Between skin and the hair over it a model often has gaps, and they open when the skin moves: more skin behind them,
/// which goes along, so that one never looks into the head.
fn behind(s: &mut Soup, w: &Work, ovals: &[Oval; 3], k: usize, mat: u32) {
    let o = &ovals[k];
    let sides: std::collections::HashSet<[u32; 2]> = s.f.iter().flat_map(|t| [[t.v[0], t.v[1]], [t.v[1], t.v[2]], [t.v[2], t.v[0]]]).collect();
    let near = |v: u32| { let p = s.p[v as usize]; let d = o.outside(flat(p)); d > -0.02 * w.a && d < 0.45 * w.a && w.on_skin(p, 0.12) };
    let mut gaps: Vec<[u32; 2]> = sides.iter().filter(|e| !sides.contains(&[e[1], e[0]]) && near(e[0]) && near(e[1])).copied().collect();
    gaps.sort_unstable();
    let gaps: Vec<Vec2> = gaps.iter().map(|e| flat(s.p[e[0] as usize].lerp(s.p[e[1] as usize], 0.5))).collect();
    if gaps.is_empty() {
        return;
    }
    let weight = s.f.iter().find(|t| t.mat == mat).map(|t| s.w[t.v[0] as usize].clone()).unwrap_or_default();
    let (n, rows) = (32, [-0.05, 0.08, 0.20, 0.34]);
    let place = |i: usize, r: usize| { let p = o.at((i % n) as f32 / n as f32 * TAU); p + (p - o.c).normalize() * rows[r] * w.a };
    // behind all that is seen there
    let depth = |p: Vec2| {
        let y = w.deep(p);
        let at = |i: i32| p + vec2((i % 5 - 2) as f32, (i / 5 - 2) as f32) * 0.03 * w.a;
        (0..25).filter_map(|i| w.v.depth(at(i))).filter(|d| *d < y + 0.12 * w.a).fold(y, f32::max) + 0.03 * w.a
    };
    let mut made: HashMap<(usize, usize), u32> = HashMap::new();
    for r in 0..rows.len() - 1 {
        for i in 0..n {
            let quad = [(i, r), (i, r + 1), (i + 1, r + 1), (i + 1, r)];
            let c = quad.iter().map(|(i, r)| place(*i, *r)).sum::<Vec2>() / 4.0;
            // where eyes and mouth are close together it would be torn by the other one
            let other = quad.iter().any(|(i, r)| (0..3).any(|j| j != k && ovals[j].outside(place(*i, *r)) < 0.0));
            if other || !gaps.iter().any(|g| g.distance(c) < 0.13 * w.a) {
                continue;
            }
            let v = quad.map(|(i, r)| *made.entry((i % n, r)).or_insert_with(|| { let p = place(i, r); s.vert(vec3(p.x, depth(p), p.y), weight.clone()) }));
            let uv = quad.map(|(i, _)| o.uv(o.at((i % n) as f32 / n as f32 * TAU)));
            s.f.push(Tri { v: [v[0], v[1], v[2]], uv: [uv[0], uv[1], uv[2]], mat });
            s.f.push(Tri { v: [v[0], v[2], v[3]], uv: [uv[0], uv[2], uv[3]], mat });
        }
    }
}

/// The colour of the picture around one place, without what is no skin.
fn plain(v: &View, skin: Vec3, at: impl Iterator<Item = Vec2>) -> Option<Vec3> {
    let mut c: Vec<[u8; 3]> = at.filter_map(|p| v.index(p)).filter(|i| v.y[*i].is_finite() && { let c = v.lab[*i]; let e = (c - skin).abs(); e.x < 24.0 && e.y + e.z < 28.0 || c.x > 0.38 * skin.x && c.x < skin.x && c.y > 0.7 * skin.y && c.z > 0.5 * c.y && e.y + e.z < 45.0 }).map(|i| v.rgb[i]).collect();
    c.sort_unstable_by_key(|c| c.iter().map(|v| *v as u32).sum::<u32>());
    let n = c.len();
    (n > 3).then(|| c[n / 4..(n * 3 / 4).max(n / 4 + 1)].iter().map(|c| vec(*c)).sum::<Vec3>() / ((n * 3 / 4).max(n / 4 + 1) - n / 4) as f32)
}
/// Paints the skin around an eye: plain on the lids, with one line of lashes.
fn lids(tile: &mut RgbaImage, o: &Oval, e: &Eye, v: &View, skin: Vec3) {
    let wide = e.width();
    const N: usize = 13;
    // typical skin above and below, from corner to corner
    let mut lines: [Vec<Option<Vec3>>; 2] = [true, false].map(|up| (0..N).map(|i| {
        let t = i as f32 / (N - 1) as f32;
        let from = if up { e.upper(t) } else { e.lower(t) };
        plain(v, skin, (0..60).map(|k| e.place(vec2(t + ((k % 6) as f32 - 2.5) * 0.02, from + if up { 1.0 } else { -1.0 } * wide * lerp(0.10, 0.27, (k / 6) as f32 / 9.0)))))
    }).collect());
    let any = lines.iter().flatten().flatten().copied().collect::<Vec<_>>();
    let mean = if any.is_empty() { vec3(214.0, 170.0, 150.0) } else { any.iter().sum::<Vec3>() / any.len() as f32 };
    for l in &mut lines {
        let known: Vec<Vec3> = (0..N).map(|i| (0..N).find_map(|d| i.checked_sub(d).and_then(|j| l[j]).or_else(|| l.get(i + d).copied().flatten())).unwrap_or(mean)).collect();
        *l = (0..N).map(|i| Some((known[i.saturating_sub(1)] + known[i] * 2.0 + known[(i + 1).min(N - 1)]) / 4.0)).collect();
    }
    // a reddish shadow under the brow is no colour of a lid: that takes the one of the skin below the eye
    let red = |c: Vec3| lab(c.to_array().map(|v| v.clamp(0.0, 255.0) as u8)).y;
    for i in 0..N {
        let (a, b) = (lines[0][i].unwrap(), lines[1][i].unwrap());
        lines[0][i] = Some(a.lerp(b, 0.8 * step(3.0, 10.0, red(a) - red(b))));
    }
    // the lashes: the darkest of what is painted along the upper lid
    let mut dark: Vec<[u8; 3]> = (0..200).filter_map(|k| { let t = (k % 40) as f32 / 39.0; v.index(e.place(vec2(t, e.upper(t) + wide * 0.02 * (k / 40) as f32))) }).filter(|i| v.y[*i].is_finite()).map(|i| v.rgb[i]).collect();
    dark.sort_unstable_by_key(|c| c.iter().map(|v| *v as u32).sum::<u32>());
    let dark = dark.get(dark.len() / 12).map_or(vec3(40.0, 26.0, 24.0), |c| vec(*c)).min(vec3(84.0, 62.0, 58.0));
    let light = |c: Vec3| lab(c.to_array().map(|v| v.clamp(0.0, 255.0) as u8)).x;
    o.paint(tile, |p| {
        let q = e.local(p);
        // beside the corners the skin above and below run together
        let (high, low) = (e.upper(q.x), e.lower(q.x));
        let up = step(-1.0, 1.0, (q.y - 0.5 * (high + low)) / (0.5 * (high - low)).max(0.12 * wide));
        let x = q.x.clamp(0.0, 1.0) * (N - 1) as f32;
        let [above, below] = lines.each_ref().map(|l| l[x as usize].unwrap().lerp(l[(x as usize + 1).min(N - 1)].unwrap(), x.fract()));
        let own = below.lerp(above, up);
        let far = e.outside(p) / wide;
        let seen = v.index(p).filter(|i| v.y[*i].is_finite()).map_or(own, |i| vec(v.rgb[i]));
        // painted lashes and folds go, brows and cheeks stay
        let side = step(0.55, 0.85, q.x);
        let mut k = 1.0 - lerp(step(0.05, 0.14, far), step(lerp(0.09, 0.17, side), lerp(0.19, 0.28, side), far), up);
        k = k.max(step(5.0, 14.0, light(own) - light(seen)).max(step(4.0, 10.0, red(seen) - red(own))) * (1.0 - step(0.22, 0.30, far)));
        let mut c = seen.lerp(own * lerp(0.94, 1.0, step(0.0, 0.10, far)), k);
        // thicker to the temple
        let t = q.x.clamp(0.0, 1.0);
        let (thick, much) = (lerp(0.016, 0.022 + 0.042 * step(0.0, 0.75, t), up), lerp(0.40 * step(0.1, 0.6, t), 0.96, up));
        c = c.lerp(dark, much * (1.0 - step(0.55 * thick, thick, far)));
        c
    });
}

/// Paints an eyeball: what the picture shows between the lids, and what the lids hide after its pattern.
fn draw(tile: &mut RgbaImage, v: &View, e: &Eye, b: &Ball, turn: Quat, k: usize) {
    let seen = |p: Vec2| (e.outside(p) < -0.045 * e.width()).then(|| v.index(p)).flatten();
    // the iris by its distance from the middle, and the white
    let mut rows: Vec<Vec<[u8; 3]>> = vec![vec![]; 25];
    let steps = (1.4 * e.radius / v.px).ceil() as i32;
    for y in -steps..=steps {
        for x in -steps..=steps {
            let d = vec2(x as f32, y as f32) * v.px;
            let q = (d.length() / e.radius * 20.0) as usize;
            if let (Some(i), true) = (seen(e.iris + d), q < 25) {
                rows[q].push(v.rgb[i]);
            }
        }
    }
    let middle = |c: &mut Vec<[u8; 3]>| -> Option<Vec3> {
        c.sort_unstable_by_key(|c| c[0] as u32 * 2 + c[1] as u32 * 5 + c[2] as u32);
        c.get(c.len() / 2).map(|c| Vec3::from(c.map(|v| v as f32)))
    };
    let mut white: Vec<[u8; 3]> = vec![];
    let (lo, hi) = (e.inner.min(e.outer), e.inner.max(e.outer));
    let n = ((hi.x - lo.x) / v.px) as i32;
    for y in -n / 2..=n / 2 {
        for x in 0..=n {
            let p = vec2(lo.x + x as f32 * v.px, (lo.y + hi.y) * 0.5 + y as f32 * v.px);
            if p.distance(e.iris) > 1.25 * e.radius {
                white.extend(seen(p).map(|i| v.rgb[i]));
            }
        }
    }
    // the lighter half: the rest lies in the shadow of the lids
    white.sort_unstable_by_key(|c| c.iter().map(|c| *c as u32).sum::<u32>());
    let white = white.get(white.len() * 2 / 3).map_or(vec3(232.0, 230.0, 228.0), |c| Vec3::from(c.map(|v| v as f32)));
    let mut line: Vec<Option<Vec3>> = rows.iter_mut().map(middle).collect();
    for i in 0..line.len() {
        if line[i].is_none() {
            line[i] = (1..25).find_map(|d| i.checked_sub(d).and_then(|j| line[j])).or(Some(vec3(70.0, 45.0, 30.0)));
        }
    }
    let size = EYE as u32;
    for y in 0..size {
        for x in 0..size {
            let d = (vec2(x as f32, y as f32) + 0.5 - EYE * 0.5) / (0.485 * EYE);
            let t = (d.length() * REACH).min(REACH * 1.05);
            let q = d.to_angle();
            let at = b.c + turn * vec3(t.sin() * q.cos(), -t.cos(), -t.sin() * q.sin()) * b.r;
            let p = flat(at);
            let from = p.distance(e.iris) / e.radius;
            let own = if at.y < b.c.y && from < 1.25 {
                let f = (from * 20.0).min(23.9);
                let c = line[f as usize].unwrap().lerp(line[f as usize + 1].unwrap(), f.fract());
                c.lerp(white, step(1.02, 1.20, from))
            } else {
                white
            };
            let c = match v.index(p).filter(|i| at.y < b.c.y && v.y[*i].is_finite()) {
                Some(i) => own.lerp(vec(v.rgb[i]), step(0.05, 0.11, -e.outside(p) / e.width())),
                None => own,
            };
            let [r, g, b] = c.to_array().map(|v| v.round().clamp(0.0, 255.0) as u8);
            tile.put_pixel(k as u32 * size + x, y, Rgba([r, g, b, 255]));
        }
    }
}

const TEETH: [f32; 4] = [320.0, 400.0, 500.0, 424.0];
const TONGUE: [f32; 4] = [320.0, 444.0, 400.0, 500.0];
const DARK: [f32; 4] = [424.0, 444.0, 500.0, 500.0];
fn on_tile(r: [f32; 4], u: f32, v: f32) -> Vec2 {
    vec2(lerp(r[0], r[2], u), TILE as f32 - lerp(r[1], r[3], v)) / TILE as f32
}
/// Teeth, tongue and the inside of the mouth.
fn swatches(tile: &mut RgbaImage) {
    let mut fill = |r: [f32; 4], f: &dyn Fn(f32, f32) -> Vec3| {
        for y in r[1] as u32 - 6..r[3] as u32 + 6 {
            for x in (r[0] as u32).saturating_sub(6)..r[2] as u32 + 6 {
                let (u, v) = (((x as f32 + 0.5 - r[0]) / (r[2] - r[0])).clamp(0.0, 1.0), ((y as f32 + 0.5 - r[1]) / (r[3] - r[1])).clamp(0.0, 1.0));
                let [a, b, c] = f(u, v).to_array().map(|v| v as u8);
                tile.put_pixel(x, y, Rgba([a, b, c, 255]));
            }
        }
    };
    fill(TEETH, &|u, v| vec3(236.0, 230.0, 220.0) * lerp(0.86, 1.0, step(0.0, 0.5, v)) * lerp(1.0, 0.80, (2.0 * u - 1.0).abs().powi(2)));
    // light at the lips, dark towards the throat
    fill(TONGUE, &|u, v| vec3(232.0, 124.0, 120.0) * lerp(1.0, 0.45, step(0.2, 1.0, v)) * (1.0 - 0.14 * (1.0 - step(0.0, 0.08, (u - 0.5).abs()))));
    fill(DARK, &|_, v| vec3(176.0, 78.0, 74.0).lerp(vec3(34.0, 9.0, 12.0), v.powf(0.7)));
}

/// Part the lips and put a dark room with teeth and a tongue behind them.
#[allow(clippy::too_many_arguments)]
fn mouth(s: &mut Soup, w: &Work, kind: &mut HashMap<u32, Kind>, mat: u32, tile: &mut RgbaImage, o: &Oval, fine: &View, is_hair: &impl Fn(&Soup, &Tri) -> bool) -> Result<()> {
    let a = w.a;
    let ring = hole(s, w, o, is_hair)?;
    let m = 16;
    let line = |q: f32| w.lip(w.mid.x + w.half * q.cos()).0;
    // the line between the lips is painted into a fold: the lips meet at its front
    let lay = |p: Vec2, f: f32| {
        let y = w.deep(p);
        let k = 1.0 - (((p.x - w.mid.x) / w.half).abs()).min(1.0).powi(4);
        if f > 0.0 { y } else { lerp(y, y.min(w.deep(p + Vec2::Y * 0.05 * a)).min(w.deep(p - Vec2::Y * 0.05 * a)), k) }
    };
    let round = patch(s, &ring, o, mat, 2 * m, &[0.0, 0.20, 0.46, 0.74], &line, &lay);
    o.paint(tile, |p| fine.index(p).filter(|i| fine.y[*i].is_finite()).map_or_else(|| vec(fine.rgb[fine.index(w.mid).unwrap_or(0)]), |i| vec(fine.rgb[i])));
    // from the corner at -X to the one at +X
    let row: Vec<u32> = (0..=m).map(|i| round[m - i]).collect();
    let lower: Vec<u32> = (0..=m).map(|i| round[(m + i) % (2 * m)]).collect();
    for i in 1..m {
        kind.insert(row[i], Kind::Lip(true));
        kind.insert(lower[i], Kind::Lip(false));
    }
    let n = m + 1;
    // back, and up or down
    let deep = [[0.035, 0.010], [0.10, 0.055], [0.30, 0.050]];
    let mut rows = [vec![row.clone()], vec![lower.clone()]];
    for [back, tall] in deep {
        let mut made: [Vec<u32>; 2] = [vec![], vec![]];
        for i in 0..n {
            let u = 2.0 * i as f32 / (n - 1) as f32 - 1.0;
            for (k, up) in [1.0, -1.0].into_iter().enumerate() {
                if k == 1 && (i == 0 || i == n - 1) {
                    let same = made[0][i];
                    made[1].push(same);
                    continue;
                }
                let of = rows[k][0][i];
                let p = s.p[of as usize];
                let mut by = vec3(-(p.x - w.mid.x) * 0.8 * back, back * a, up * tall * a * (1.0 - u.powi(4)));
                // below a full lip the skin goes back: the room stays behind it
                by.y = by.y.max(w.deep(flat(p + by)) + 0.5 * back.min(0.08) * a - p.y);
                let weight = s.w[of as usize].clone();
                let v = s.vert(p + by, weight);
                kind.insert(v, Kind::With(of, by));
                made[k].push(v);
            }
        }
        let [x, y] = made;
        rows[0].push(x);
        rows[1].push(y);
    }
    let quad = |s: &mut Soup, v: [u32; 4], uv: [Vec2; 4], mat: u32, turn: bool| {
        for t in [[0, 1, 2], [0, 2, 3]] {
            let t = if turn { [t[0], t[2], t[1]] } else { t };
            let v3 = t.map(|k: usize| v[k]);
            if v3[0] != v3[1] && v3[1] != v3[2] && v3[0] != v3[2] {
                s.f.push(Tri { v: v3, uv: t.map(|k| uv[k]), mat });
            }
        }
    };
    for (k, rows) in rows.iter().enumerate() {
        for r in 0..rows.len() - 1 {
            for i in 0..n - 1 {
                let v = [rows[r][i], rows[r][i + 1], rows[r + 1][i + 1], rows[r + 1][i]];
                let (uv, m) = if r == 0 {
                    // the colour of the lip itself, not that of the line
                    let u = [i, i + 1].map(|i| o.uv(flat(s.p[row[i] as usize]) + Vec2::Y * a * if k == 0 { 0.045 } else { -0.05 }));
                    ([u[0], u[1], u[1], u[0]], mat)
                } else {
                    let (x, y) = ((i as f32) / (n - 1) as f32, (r - 1) as f32 / 2.0);
                    let d = 1.0 / (n - 1) as f32;
                    ([on_tile(DARK, x, y), on_tile(DARK, x + d, y), on_tile(DARK, x + d, y + 0.5), on_tile(DARK, x, y + 0.5)], mat)
                };
                quad(s, v, uv, m, k == 0);
            }
        }
    }
    let (u, l) = (&rows[0][deep.len()], &rows[1][deep.len()]);
    for i in 0..n - 1 {
        quad(s, [l[i], l[i + 1], u[i + 1], u[i]], [on_tile(DARK, 0.5, 1.0); 4], mat, false);
    }
    // teeth: one light bow behind the upper lip
    let weight = s.w[row[n / 2] as usize].clone();
    let back = |x: f32| w.deep(w.lip(x).0);
    let deepest = back(w.mid.x);
    let m = 10;
    let mut ids = vec![];
    for i in 0..=m {
        let u = 2.0 * i as f32 / m as f32 - 1.0;
        let x = w.mid.x + u * 0.78 * w.half;
        let z = lerp(w.mid.y, w.lip(x).0.y, 0.5);
        let y = (deepest + 0.35 * u * u * w.half).max(back(x)) + 0.055 * a;
        // their edge shows below the upper lip as soon as the mouth opens
        for z1 in [0.055, lerp(-0.055, 0.015, u.powi(4))] {
            let v = s.vert(vec3(x, y, z + z1 * a), weight.clone());
            kind.insert(v, Kind::Jaw(0.0));
            ids.push(v);
        }
    }
    for i in 0..m {
        let q = [ids[2 * i + 1], ids[2 * i + 3], ids[2 * i + 2], ids[2 * i]];
        let (x, d) = (i as f32 / m as f32, 1.0 / m as f32);
        quad(s, q, [on_tile(TEETH, x, 1.0), on_tile(TEETH, x + d, 1.0), on_tile(TEETH, x + d, 0.0), on_tile(TEETH, x, 0.0)], mat, false);
    }
    let (c, size) = (vec3(w.mid.x, deepest + 0.19 * a, w.mid.y - 0.070 * a), vec3(0.58 * w.half, 0.13 * a, 0.045 * a));
    let (cols, lines) = (6, 4);
    let mut ids = vec![];
    for j in 0..=lines {
        for i in 0..=cols {
            let (x, y) = (2.0 * i as f32 / cols as f32 - 1.0, 2.0 * j as f32 / lines as f32 - 1.0);
            // a square made round
            let d = vec2(x * (1.0 - 0.5 * y * y).sqrt(), y * (1.0 - 0.5 * x * x).sqrt());
            let h = (1.0 - d.length_squared()).max(0.0).sqrt() - 0.25 * (-(d.x / 0.18).powi(2)).exp() * (1.0 - d.length()).max(0.0);
            let mut p = c + size * vec3(d.x, d.y, h);
            p.y = p.y.max(w.deep(flat(p)) + 0.05 * a);
            let v = s.vert(p, weight.clone());
            kind.insert(v, Kind::Jaw(0.80));
            ids.push(v);
        }
    }
    for j in 0..lines {
        for i in 0..cols {
            let k = j * (cols + 1) + i;
            let (x, y, dx, dy) = (i as f32 / cols as f32, j as f32 / lines as f32, 1.0 / cols as f32, 1.0 / lines as f32);
            quad(s, [ids[k], ids[k + 1], ids[k + cols + 2], ids[k + cols + 1]], [on_tile(TONGUE, x, y), on_tile(TONGUE, x + dx, y), on_tile(TONGUE, x + dx, y + dy), on_tile(TONGUE, x, y + dy)], mat, false);
        }
    }
    Ok(())
}
