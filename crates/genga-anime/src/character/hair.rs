//! Hair: clumps of strands that start on the scalp, run over the head and fall, with a tapered tip.
//! Works in head coordinates (see `head.rs`).

use super::{body::*, geo::*, head::*, props::{Press, presses, slant}, rig::*, spec::*};
use genga_core::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// The skull as an egg, for everything above the ears.
const MID: Vec3 = vec3(0.0, 0.022, 0.55);
/// How far the outside of loose hair is from the skull. All of it is one smooth layer; the locks come out of
/// it on their way down, so that lines are only drawn where locks part.
const LAYER: f32 = 0.074;
/// how thick a lock is that lies on the head
const FLAT: f32 = 0.020;

pub struct Wig<'a> {
    h: &'a HeadShape,
    body: &'a Body,
    p: &'a Person,
    egg: Vec3,
    rng: Rng,
    pub shape: Shape,
    mat: u16,
    mat2: u16,
    /// hair cut down to the skin
    stub: u16,
    clumps: Vec<Clump>,
    /// corkscrews: middle line, radius, group
    curls: Vec<(Vec<Vec3>, f32, usize)>,
}
#[derive(Clone, Debug)]
struct Clump {
    path: Vec<Vec3>,
    /// share of the path that lies on the head
    lies: f32,
    width: f32,
    thick: f32,
    /// swings together with the others of this number; 0 = fixed to the head
    group: usize,
    mat: u16,
    /// width along the way: how early it thins out, 0 late .. 1 early
    taper: f32,
    /// the root is as wide as this
    root: f32,
    /// line width at the tip
    line: f32,
    /// middle line of the bundle it belongs to: its outside looks away from there
    core: Option<Vec3>,
    blunt: bool,
}
/// How a clump leaves the head.
#[derive(Clone, Copy)]
struct Fall {
    len: f32,
    /// 0 = floats, 1 = hangs
    weight: f32,
    /// the tip turns out (+) or in (-)
    flick: f32,
    /// sideways bow
    bow: f32,
    wave: f32,
    waves: f32,
    /// distance from the skull
    lift: f32,
    /// goes on in this direction instead of along the head
    dir: Option<Vec3>,
    /// from the shoulders on: 1 = down the back, -1 = in front of the chest
    back: f32,
}
impl Default for Fall {
    fn default() -> Self {
        Fall { len: 0.3, weight: 1.0, flick: 0.0, bow: 0.0, wave: 0.0, waves: 2.0, lift: 0.045, dir: None, back: 0.0 }
    }
}
type At = (f32, f32);
/// The skull as an egg: half sizes.
fn egg_of(h: &HeadShape) -> Vec3 {
    vec3(h.bare(FRAC_PI_2, 0.6, 0.0).x, 0.438, 0.45)
}
/// On the side of the head below the egg.
fn side_at(h: &HeadShape, a: f32, z: f32, out: f32) -> Vec3 {
    // the rows of the head are tilted: find the one that passes here
    let (mut lo, mut hi) = (if a.cos() > 0.2 { 0.0 } else { -0.2 }, 1.0);
    for _ in 0..18 {
        let q = (lo + hi) * 0.5;
        if h.bare(a, q, 0.0).z > z { hi = q } else { lo = q }
    }
    let p = h.bare(a, (lo + hi) * 0.5, 0.0);
    p + vec3(p.x, p.y - 0.03, 0.0).normalize_or(Vec3::Y) * out
}
/// A place on the head at an angle from the front and a height, `out` away: for things worn on it.
pub fn scalp(h: &HeadShape, a: f32, z: f32, out: f32) -> Vec3 {
    let egg = egg_of(h);
    let k = ((z - MID.z) / egg.z).clamp(-0.98, 1.0);
    let r = (1.0 - k * k).max(0.0).sqrt();
    let top = MID + vec3(a.sin() * r, -a.cos() * r, k) * (egg + out);
    top.lerp(side_at(h, a, z, out), smoothstep(MID.z + 0.03, MID.z - 0.03, z))
}
/// Hair under a hat or a band lies flat.
fn press(p: Vec3, by: &[Press], egg: Vec3) -> Vec3 {
    let mut q = p;
    for b in by {
        let (w, lift) = match *b {
            Press::Above(l) => (smoothstep(-0.07, 0.0, p.z - slant(l, p.y)), 0.058),
            Press::Ring(l, half) => (1.0 - smoothstep(half, half + 0.09, (p.z - slant(l, p.y)).abs()), 0.066),
            Press::Arc(y, half) => (smoothstep(0.55, 0.7, p.z) * (1.0 - smoothstep(half, half + 0.08, (p.y - y).abs())), 0.078),
        };
        let e = (q - MID) / (egg + lift);
        let l = e.length();
        if l > 1.0 && w > 0.0 {
            q = q.lerp(MID + e / l * (1.0 + (l - 1.0).min(0.6) * 0.05) * (egg + lift), w);
        }
    }
    q
}
/// Hair stands a little higher on top of the head.
fn crown(p: Vec3) -> f32 {
    0.006 * smoothstep(0.24, 0.02, vec2(p.x, p.y - 0.03).length()) * smoothstep(0.8, 0.95, p.z)
}

impl<'a> Wig<'a> {
    pub fn new(h: &'a HeadShape, body: &'a Body, p: &'a Person, mat: u16, mat2: u16, stub: u16) -> Self {
        Wig { h, body, p, egg: egg_of(h), rng: Rng::new(p.seed ^ 0x68a1), shape: Shape::default(), mat, mat2, stub, clumps: vec![], curls: vec![] }
    }
    fn deg(a: f32, q: f32) -> At {
        (a.to_radians(), q)
    }
    /// Direction on the unit ball for angle and height on the skull.
    fn on(&self, (a, z): At) -> Vec3 {
        let k = ((z - MID.z) / self.egg.z).clamp(-0.98, 1.0);
        let r = (1.0 - k * k).max(0.0).sqrt();
        vec3(a.sin() * r, -a.cos() * r, k)
    }
    fn skull(&self, d: Vec3, lift: f32) -> Vec3 {
        let p = MID + d * (self.egg + lift);
        if p.z < MID.z { self.outside(p, lift) } else { p }
    }
    /// Push a point out of head, neck and trunk.
    fn outside(&self, p: Vec3, lift: f32) -> Vec3 {
        if p.z >= MID.z {
            let e = (p - MID) / (self.egg + lift);
            let l = e.length();
            return if l < 1.0 { MID + e / l.max(1e-4) * (self.egg + lift) } else { p };
        }
        if p.z > 0.02 {
            let front = self.h.bare(0.0, p.z, 0.0);
            let side = self.h.bare(FRAC_PI_2, p.z, 0.0);
            let back = self.h.bare(PI, p.z, 0.0);
            let rows = [side.x + lift, side.y, side.y - front.y + lift, back.y - side.y + lift];
            let y = p.y - rows[1];
            let d = if y < 0.0 { rows[2] } else { rows[3] };
            let l = ((p.x / rows[0]).abs().powf(2.2) + (y / d).abs().powf(2.2)).powf(1.0 / 2.2);
            return if l < 1.0 { vec3(p.x / l.max(0.05), rows[1] + y / l.max(0.05), p.z) } else { p };
        }
        // neck and trunk in metres
        let k = self.body.head;
        let w = p * k + self.body.chin;
        let [rw, f, b, y, n] = self.body.torso_row(w.z);
        let out = 0.016 * self.body.u + lift * k * 0.5;
        // the shoulders are wider than the trunk
        let slope = smoothstep(self.body.shoulder.z + 0.055 * self.body.u, self.body.shoulder.z, w.z);
        let rw = lerp(rw, rw.max(self.body.shoulder.x * 1.1), slope) + out;
        if w.x.abs() >= rw {
            return p;
        }
        let round = (1.0 - (w.x.abs() / rw).powf(n)).powf(1.0 / n);
        let (yf, yb) = (y - (f + out) * round, y + (b + out) * round);
        if w.y <= yf || w.y >= yb {
            return p;
        }
        let y = if w.y < y { yf } else { yb };
        vec3(p.x, (y - self.body.chin.y) / k, p.z)
    }
    /// From `from` over the head to `via`, then falling.
    fn comb(&mut self, from: At, via: At, f: Fall) -> (Vec<Vec3>, f32) {
        let (a, b) = (self.on(from), self.on(via));
        let angle = a.dot(b).clamp(-1.0, 1.0).acos().max(1e-3);
        let arc = angle * 0.43;
        let n = 9;
        let mut p: Vec<Vec3> = (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                let d = (a * ((1.0 - t) * angle).sin() + b * (t * angle).sin()) / angle.sin().max(1e-3);
                {
                    let q = self.skull(d.normalize_or(a), f.lift * (0.38 + 0.62 * smoothstep(0.0, 0.32, t)));
                    // a round crown instead of a flat one
                    q + Vec3::Z * crown(q)
                }
            })
            .collect();
        if f.len <= 0.0 {
            return (p, 1.0);
        }
        let dir = f.dir.unwrap_or((p[n] - p[n - 1]).normalize_or(Vec3::NEG_Z));
        let free = self.fall(p[n], dir, f);
        p.extend(&free[1..]);
        (p, arc / (arc + f.len))
    }
    fn fall(&mut self, start: Vec3, dir: Vec3, f: Fall) -> Vec<Vec3> {
        let n = ((f.len / 0.05).ceil() as usize).clamp(6, 44);
        let ds = f.len / n as f32;
        let mut out = vec![start];
        let (mut p, mut d) = (start, dir);
        let away = vec3(start.x, start.y - 0.03, 0.0).normalize_or(Vec3::Y);
        let side = away.cross(Vec3::Z);
        let behind = self.outside(vec3(start.x * 0.8, (self.body.shoulder.y - self.body.chin.y) / self.body.head + 0.10, -0.40), f.lift).y - 0.02;
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            let pull = Vec3::NEG_Z * f.weight * ds * 6.5 + away * f.flick * ds * 9.0 * smoothstep(0.45, 1.0, t) + side * f.bow * ds * 3.0;
            // in front of the chest it lies down as soon as it is there
            let over = smoothstep(0.32, 0.02, p.z) * (-f.back).max(0.0) * (1.0 - smoothstep(-0.10, -0.26, p.y));
            let pull = pull + vec3(-p.x * 1.3, -1.0, 0.0) * over * ds * 7.0;
            d = (d + pull).normalize_or(Vec3::NEG_Z);
            let mut q = p + d * ds;
            // or it is behind the shoulders before it reaches them
            if f.back > 0.0 {
                let k = smoothstep(0.56, -0.10, q.z) * f.back;
                q.y = q.y.max(lerp(start.y, behind, k));
                q.x = q.x.signum() * q.x.abs().min(lerp(start.x.abs().max(q.x.abs()), 0.36 + 0.10 * start.x.abs(), k));
            }
            let clear = self.outside(q, f.lift * lerp(1.0, 0.75, t));
            // do not jump: slide along the surface
            let step = clear - p;
            p = if step.length() > ds * 1.6 { p + step.normalize() * ds * 1.6 } else { clear };
            d = (p - *out.last().unwrap()).normalize_or(d);
            out.push(p);
        }
        if f.wave != 0.0 {
            let phase = self.rng.f32() * TAU;
            for (i, q) in out.iter_mut().enumerate() {
                let t = i as f32 / n as f32;
                let a = phase + t * f.waves * TAU;
                *q += (side * a.sin() + away * 0.6 * (a.cos() + 0.6)) * f.wave * smoothstep(0.0, 0.35, t);
            }
        }
        out
    }
    fn clump(&mut self, (path, lies): (Vec<Vec3>, f32), width: f32, group: usize) -> &mut Clump {
        self.clumps.push(Clump { path, lies, width, thick: (width * 0.30).min(0.066), group, mat: self.mat, taper: 0.5, root: 0.35, line: 1.0, core: None, blunt: false });
        self.clumps.last_mut().unwrap()
    }
    fn wiggle(&mut self, by: f32) -> f32 {
        self.rng.range(-by, by)
    }

    /// Height of the hairline: 0 = front.
    fn hairline(&self, a: f32) -> f32 {
        let d = a.abs().to_degrees();
        // forehead, temples, over the ears, nape
        Table::new(vec![(0.0, [0.770]), (25.0, [0.760]), (48.0, [0.700]), (64.0, [0.58]), (80.0, [0.47]), (96.0, [0.425]), (112.0, [0.34]), (130.0, [0.265]), (155.0, [0.215]), (180.0, [0.205])]).at(d)[0]
    }
    /// A smooth layer over the scalp that ends at the hairline.
    fn cap(&mut self, lift: f32, border: impl Fn(f32) -> f32) {
        let few = self.p.faces.is_some();
        let (cols, rows) = if few { (32, 11) } else { (72, 24) };
        // shaved hair: a coarse net needs more room over the skin
        let (shaved, lift) = (lift < 0.04, if few && lift < 0.04 { lift + 0.008 } else { lift });
        let head = Skin::one(b::HEAD);
        let ids: Vec<Vec<u32>> = (0..rows)
            .map(|r| {
                (0..cols)
                    .map(|c| {
                        let a = c as f32 / cols as f32 * TAU;
                        let low = self.hairline(wrap(a));
                        let t = r as f32 / (rows - 1) as f32;
                        let z = if !shaved { lerp(low, 1.0, t.powf(0.85)) } else if r == 0 { low } else { lerp(low + 0.012, 1.0, ((r - 1) as f32 / (rows - 2) as f32 * 1.5708).sin().min(1.0)) };
                        // sunk in at the edge, so that it grows out of the skin
                        let out = if shaved { if r == 0 { -0.014 } else { lift + smoothstep(1.7, 2.3, wrap(a).abs()) * (1.0 - smoothstep(0.12, 0.30, z - low)) * if few { 0.014 } else { 0.006 } } } else { lerp(-0.012, lift, smoothstep(0.0, lerp(0.17, 0.07, smoothstep(0.8, 1.4, wrap(a).abs())), z - low)) };
                        let p = if z > MID.z {
                            // as far out as the skull itself, wherever that is
                            let q = self.side_at(a, z.min(0.998), 0.0);
                            let q = q + ((q - MID) / (self.egg * self.egg)).normalize_or(Vec3::Z) * out;
                            // round on top
                            if !shaved { q.lerp(MID + self.on((a, z)) * (self.egg + out), smoothstep(0.66, 0.84, z)) } else { q }
                        } else { self.side_at(a, z, out) };
                        let p = p + Vec3::Z * crown(p) * smoothstep(0.0, 0.028, lift - 0.014);
                        let v = Vert { n: (p - MID).normalize_or(Vec3::Z), ..Vert::new(p, head).line(if !shaved { smoothstep(0.05, 0.16, z - low) } else { 0.0 }) };
                        self.shape.vert(v)
                    })
                    .collect()
            })
            .collect();
        for r in 0..rows - 1 {
            for c in 0..cols {
                let mid = wrap((c as f32 + 0.5) / cols as f32 * TAU);
                let mat = if self.shape.verts[ids[r][c] as usize].p.z < border(mid.to_degrees().abs()) { self.stub } else { self.mat };
                let d = (c + 1) % cols;
                let v = [ids[r][c], ids[r][d], ids[r + 1][d], ids[r + 1][c]];
                let u = |c: usize| c as f32 / cols as f32 * 0.98 + 0.01;
                let q = |i: u32, u: f32| vec2(u, self.height_uv(self.shape.verts[i as usize].p));
                let uv = [q(v[0], u(c)), q(v[1], u(c + 1)), q(v[2], u(c + 1)), q(v[3], u(c))];
                self.shape.quad(v, uv, mat);
            }
        }
    }
    fn side_at(&self, a: f32, z: f32, out: f32) -> Vec3 {
        side_at(self.h, a, z, out)
    }
    /// 1 at the crown, 0.5 at the widest place of the head.
    fn height_uv(&self, p: Vec3) -> f32 {
        let d = p - vec3(0.0, 0.022, 0.52);
        (0.5 + d.z.atan2(vec2(d.x, d.y).length()) / PI).clamp(0.35, 0.999)
    }

    // ------------------------------------------------------------ building blocks of styles

    /// A lock on the layer, along places given as (degrees from the front, height). The last one is its point.
    fn drape(&mut self, way: &[(f32, f32)], width: f32, rise: f32, mat: u16) -> &mut Clump {
        let table = Table::new(way.iter().enumerate().map(|(i, (a, z))| (i as f32, [a.to_radians(), *z])).collect());
        let vol = self.p.hair.volume;
        let n = 18;
        let path = (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                let [a, z] = table.at(t * (way.len() - 1) as f32);
                // just below the layer, out of it on the way, and closer to the face at the end
                let out = LAYER * vol - FLAT - 0.006 + (0.008 + rise) * smoothstep(0.10, 0.60, t) - 0.012 * smoothstep(0.55, 1.0, t);
                let p = scalp(self.h, a, z, out);
                p + Vec3::Z * crown(p)
            })
            .collect();
        let c = self.clump((path, 1.0), width, 0);
        (c.mat, c.taper, c.root, c.thick) = (mat, 0.58, 0.75, FLAT);
        c
    }
    /// Clumps from the crown all around the back and sides, between two angles (degrees from the front).
    #[allow(clippy::too_many_arguments)]
    fn around(&mut self, n: usize, a0: f32, via: f32, width: f32, messy: f32, groups: usize, fall: impl Fn(f32) -> Fall) {
        // broad and narrow locks next to each other
        let wide: Vec<f32> = (0..n).map(|_| self.rng.range(0.62, 1.42)).collect();
        let whole: f32 = wide.iter().sum();
        let mut from = 0.0;
        for w in wide {
            let t = (from + w * 0.5) / whole;
            from += w;
            let share = w * n as f32 / whole;
            let a = lerp(a0, 360.0 - a0, t);
            let a = a + self.wiggle(messy * 4.0);
            let part = self.part(a);
            let mut f = fall(a);
            f.len *= (0.97 + 0.06 * share) * (1.0 + self.wiggle(0.04 + 0.12 * messy));
            f.flick += self.wiggle(0.25 * messy);
            f.bow += self.wiggle(0.10 + 0.25 * messy);
            f.lift *= 1.0 + self.wiggle(0.18);
            let group = if groups == 0 { 0 } else { 1 + ((a - a0) / (360.0 - 2.0 * a0) * groups as f32) as usize % groups };
            // long hair keeps its weight further down, and its ends are not cut in one line
            let taper = if f.len > 0.6 { 0.50 } else { 0.52 };
            if f.len > 0.6 {
                f.len *= 1.0 + self.wiggle(0.10);
            }
            self.lock(part, Self::deg(a, via), f, width * share, group, taper);
        }
    }
    /// A lock of hair: one broad strand and two or three narrow ones on it that end elsewhere.
    fn lock(&mut self, from: At, via: At, f: Fall, width: f32, group: usize, taper: f32) {
        let path = self.comb(from, via, f);
        let c = self.clump(path, width * 1.10, group);
        c.taper = taper;
        let n = if width > 0.30 { 2 } else { 1 };
        let first = (self.rng.next_u32() >> 31) as f32 * 2.0 - 1.0;
        for i in 0..n {
            let side = [first, -first, first * 0.25][i];
            let off = side * width * self.rng.range(0.30, 0.46);
            let g = Fall { len: f.len * self.rng.range(0.78, 1.10), bow: f.bow + self.wiggle(0.22), flick: f.flick + self.wiggle(0.12), lift: f.lift + 0.004 + 0.003 * i as f32, ..f };
            let turn = off / 0.42;
            let path = self.comb((from.0 + turn * 0.35, from.1), (via.0 + turn, via.1), g);
            let w = width * self.rng.range(0.34, 0.56);
            let c = self.clump(path, w, group);
            (c.taper, c.line, c.thick) = (taper + 0.15, 0.55, w * 0.34);
        }
    }
    /// Where the hair that ends up at angle `a` starts: along the parting.
    fn part(&mut self, a: f32) -> At {
        let side = match self.p.hair.fringe { _ if self.p.hair.style == HairStyle::SidePart => 22.0, Fringe::Side | Fringe::OverEye => 9.0, _ => 0.0 };
        if matches!(self.p.hair.style, HairStyle::Short | HairStyle::Messy | HairStyle::Swept | HairStyle::Curly | HairStyle::Spiky) {
            return Self::deg(a + 180.0, 0.985);
        }
        let k = (1.0 - (a - 180.0).abs() / 180.0).clamp(0.0, 1.0); // 0 front .. 1 back
        let z = lerp(0.925, 0.990, smoothstep(0.1, 0.62, k));
        // the crown sits a little behind the highest point
        if k > 0.62 { Self::deg(a, 0.985) } else { Self::deg(if a < 180.0 { side + 8.0 + 26.0 * k } else { side - 8.0 - 26.0 * k }, z) }
    }

    fn fringe(&mut self) {
        let kind = self.p.hair.fringe;
        let (eye, brow) = (self.h.eye.z, self.h.eye.brow_z);
        let m2 = if self.p.hair.mix == "fringe" && self.p.hair.color2.is_some() { self.mat2 } else { self.mat };
        let tousled = matches!(self.p.hair.style, HairStyle::Messy | HairStyle::Short | HairStyle::Spiky | HairStyle::LongSpiky | HairStyle::Curly | HairStyle::Swept);
        let parted = self.p.hair.style == HairStyle::SidePart;
        // degrees near the crown, at the forehead and at the point; height of the point over the eyes; width; how
        // far it stands out
        type Lock = (f32, f32, f32, f32, f32, f32);
        let mut all: Vec<Lock> = match kind {
            Fringe::Open => return,
            Fringe::Natural | Fringe::Choppy if tousled => vec![
                (-36.0, -49.0, -58.0, -0.105, 0.17, 0.000), (-26.0, -36.0, -41.0, 0.075, 0.17, 0.010), (-13.0, -13.0, -5.0, 0.045, 0.15, 0.003),
                (-2.0, 1.0, 9.0, 0.015, 0.18, 0.015), (16.0, 23.0, 28.0, 0.090, 0.17, 0.002), (27.0, 37.0, 47.0, -0.060, 0.19, 0.012), (36.0, 50.0, 57.0, -0.120, 0.15, 0.004),
            ],
            Fringe::Natural | Fringe::Choppy => vec![
                (-42.0, -55.0, -64.0, -0.105, 0.15, 0.012), (-32.0, -43.0, -56.0, -0.120, 0.20, 0.000), (-22.0, -32.0, -43.0, 0.060, 0.18, 0.014), (-16.0, -20.0, -28.0, 0.082, 0.10, 0.003),
                (-7.0, -8.0, -21.0, 0.015, 0.18, 0.016), (3.0, 3.0, 0.0, 0.090, 0.11, 0.004), (11.0, 14.0, 17.0, 0.085, 0.15, 0.013), (23.0, 29.0, 34.0, 0.010, 0.18, 0.003),
                (33.0, 42.0, 50.0, -0.055, 0.17, 0.013), (42.0, 55.0, 63.0, -0.110, 0.15, 0.001),
            ],
            Fringe::Blunt => {
                // one height, but still locks: broad and narrow ones side by side, each with its point
                let mut out = vec![];
                let mut left = -60.0f32;
                let mut narrow = false;
                while left < 56.0 {
                    let wide = if narrow { self.rng.range(6.0, 9.0) } else { self.rng.range(13.0, 20.0) }.min(62.0 - left);
                    let a = left + wide * 0.5;
                    left += wide;
                    let end = brow - eye - 0.030 + if narrow { 0.035 } else { 0.0 } - 0.060 * (a / 56.0).abs().powf(1.8) + self.wiggle(0.012);
                    out.push((a * 0.72, a, a * 1.04 - 3.0 + self.wiggle(2.5), end, wide.to_radians() * 0.62, if narrow { 0.002 } else { self.rng.range(0.006, 0.016) }));
                    narrow = !narrow && self.rng.next_u32() >> 30 != 0;
                }
                out
            }
            Fringe::Side => vec![
                (-22.0, -48.0, -60.0, -0.105, 0.17, 0.000), (-8.0, -36.0, -52.0, -0.040, 0.19, 0.012), (4.0, -20.0, -39.0, 0.030, 0.19, 0.004), (14.0, -4.0, -22.0, 0.065, 0.18, 0.015), (22.0, 10.0, -5.0, 0.105, 0.15, 0.005),
                (30.0, 25.0, 25.0, 0.110, 0.14, 0.002), (34.0, 38.0, 45.0, 0.045, 0.17, 0.012), (40.0, 52.0, 61.0, -0.085, 0.16, 0.003),
            ],
            // one eye is behind the hair
            Fringe::OverEye => vec![
                (-22.0, -50.0, -60.0, -0.170, 0.17, 0.000), (-8.0, -38.0, -48.0, -0.200, 0.21, 0.012), (4.0, -22.0, -32.0, -0.175, 0.21, 0.004), (14.0, -6.0, -17.0, -0.080, 0.18, 0.016), (22.0, 10.0, 2.0, 0.075, 0.14, 0.005),
                (30.0, 24.0, 23.0, 0.110, 0.14, 0.002), (34.0, 38.0, 46.0, 0.040, 0.17, 0.012), (40.0, 52.0, 61.0, -0.085, 0.16, 0.003),
            ],
            Fringe::Middle => [-1.0f32, 1.0].into_iter().flat_map(|s| [(4.0, 17.0, 30.0, 0.100, 0.13, 0.013), (6.0, 29.0, 42.0, 0.030, 0.17, 0.003), (10.0, 41.0, 53.0, -0.070, 0.18, 0.014), (20.0, 53.0, 63.0, -0.130, 0.15, 0.002)].map(|(a, b, c, z, w, o)| (a * s, b * s, c * s, z, w, o))).collect(),
        };
        let choppy = (kind == Fringe::Choppy) as u32 as f32;
        for (root, a, tip, end, width, out) in all.drain(..) {
            let end = eye + end + 0.035 * choppy * (1.0 + self.wiggle(1.0)) + self.wiggle(0.008);
            let turn = self.wiggle(1.2);
            // with a parting all come from that line
            let start = if parted { (29.0, 0.95) } else { (root, 0.945) };
            self.drape(&[start, (a + turn, 0.765), (lerp(a, tip, 0.30) + turn, lerp(0.765, end, 0.55)), (tip + turn, end)], width, out, m2);
            // a thin one that ends elsewhere
            if width > 0.16 {
                let s = if (self.rng.next_u32() >> 31) == 0 { 1.0 } else { -1.0 };
                let b = a + s * width * 52.0;
                let e = lerp(end, 0.765, self.rng.range(0.10, 0.34));
                let c = self.drape(&[(root, 0.945), (b, 0.765), (lerp(b, tip, 0.35), lerp(0.765, e, 0.55)), (lerp(b, tip, 0.45) + s * 2.0, e)], width * 0.42, out + 0.005, m2);
                (c.taper, c.line) = (0.7, 0.8);
            }
        }
    }
    /// Locks in front of the ears.
    fn locks(&mut self, len: f32, width: f32, blunt: bool, group: usize) {
        for (i, s) in [1.0, -1.0].iter().enumerate() {
            for (a, w, l) in if len > 0.5 && !blunt { [(66.0, 1.05, 0.42), (73.0, 1.15, 0.86)] } else { [(66.0, 1.0, 1.0), (74.0, 0.80, 0.86)] } {
                let f = Fall { len: len * l * (1.0 + self.wiggle(0.03)), flick: -0.08, wave: if len > 0.5 { 0.026 } else { 0.0 }, waves: 0.75, lift: LAYER * self.p.hair.volume - FLAT - 0.004, back: if len > 0.5 { -0.6 } else { 0.0 }, ..Default::default() };
                let path = self.comb(Self::deg(40.0 * s, 0.955), Self::deg(a * s, 0.62), f);
                let c = self.clump(path, width * w, if group > 0 { group + i } else { 0 });
                c.blunt = blunt;
                c.taper = if blunt { 0.0 } else { 0.55 };
            }
        }
    }
    /// All hair combed from the hairline to one place, tight on the head.
    fn gather(&mut self, tie: At, n: usize, a0: f32, a1: f32, width: f32, lift: f32) {
        for i in 0..n {
            let a = lerp(a0, a1, (i as f32 + 0.5) / n as f32);
            let z = self.hairline(wrap(a.to_radians())) + 0.012;
            let path = self.comb(Self::deg(a, z), tie, Fall { len: 0.0, lift, ..Default::default() });
            let c = self.clump(path, width, 0);
            c.root = 0.75;
            c.taper = 0.35;
            c.line = 0.7;
            c.thick = width * 0.22;
        }
    }
    /// A tail from a point: `n` clumps that leave in direction `dir`.
    #[allow(clippy::too_many_arguments)]
    fn tail(&mut self, at: Vec3, dir: Vec3, n: usize, f: Fall, width: f32, spread: f32, group: usize) {
        let d = dir.normalize();
        let x = d.any_orthonormal_vector();
        let y = d.cross(x);
        for i in 0..n {
            let a = i as f32 / n as f32 * TAU + 0.4;
            let ring = if i == 0 { 0.0 } else { 1.0 };
            let o = (x * a.cos() + y * a.sin()) * ring;
            let mut g = f;
            g.len *= 1.0 - 0.10 * ring + self.wiggle(0.07);
            g.bow += self.wiggle(0.12);
            let start = at + o * spread * 0.35;
            let mut path = self.fall(start, (d + o * 0.55).normalize(), g);
            // the tail swells below the tie and closes to the tip
            let m = path.len() as f32 - 1.0;
            for (k, p) in path.iter_mut().enumerate() {
                let t = k as f32 / m;
                *p += o * spread * (PI * t.powf(0.7)).sin() * 0.55;
            }
            let w = width * (1.0 + self.wiggle(0.15));
            let c = self.clump((path, 0.0), w, group);
            c.taper = 0.45;
            c.root = 0.45;
            c.thick = width * 0.42;
            c.core = Some(at);
        }
    }
    /// A ring around the start of a tail.
    fn tie(&mut self, at: Vec3, dir: Vec3, r: f32, mat: u16) {
        let d = dir.normalize();
        let x = d.any_orthonormal_vector();
        let y = d.cross(x);
        self.shape.sheet(16, 8, true, mat, |u, v| vec2(u, v), |u, v| {
            let (a, b) = (u * TAU, v * TAU);
            let o = x * a.cos() + y * a.sin();
            Vert::new(at + o * (r + 0.30 * r * b.cos()) - d * b.sin() * r * 0.42, Skin::one(b::HEAD))
        });
    }
    /// A plait along a path.
    fn plait(&mut self, path: &[Vec3], r: f32, group: usize) {
        let line = Path::new(path);
        let turns = (line.length() / (r * 2.9)).round().max(2.0);
        for k in 0..3 {
            let phase = k as f32 / 3.0 * TAU;
            let n = (turns * 8.0) as usize + 4;
            let pts: Vec<Vec3> = (0..=n)
                .map(|i| {
                    let t = i as f32 / n as f32;
                    let d = line.dir(t);
                    let x = d.cross(Vec3::Y).normalize_or(Vec3::X);
                    let y = x.cross(d);
                    let a = phase + t * turns * TAU / 1.5;
                    let s = r * lerp(1.0, 0.62, t);
                    line.at(t) + x * a.sin() * s * 0.62 + y * (2.0 * a).sin() * s * 0.40
                })
                .collect();
            let c = self.clump((pts, 0.0), r * 1.25, group);
            c.taper = 0.1;
            c.root = 0.7;
            c.thick = r * 0.95;
            c.line = 0.8;
            c.core = Some(path[0]);
        }
    }
    /// A ball of wound hair.
    fn knot(&mut self, at: Vec3, r: Vec3, axis: Vec3) {
        let z = axis.normalize();
        let x = z.any_orthonormal_vector();
        let y = z.cross(x);
        let head = Skin::one(b::HEAD);
        let mat = self.mat;
        let seed = self.rng.next_u32();
        let (cols, rows) = if self.p.faces.is_some() { (14, 8) } else { (28, 15) };
        self.shape.sheet(cols, rows, true, mat, |u, v| vec2((u * 2.0).fract() * 0.4 + 0.2, 0.40 + 0.42 * v), |u, v| {
            let (a, k) = (u * TAU, (v - 0.5) * PI);
            // grooves that wind around
            let g = ((a * 3.0 + v * 9.0).sin().abs()).powf(0.5);
            let d = x * a.cos() * k.cos() + y * a.sin() * k.cos() + z * k.sin();
            let s = 0.90 + 0.11 * g + 0.02 * noise(d * 4.0, seed);
            Vert { n: d.lerp(at.normalize_or(Vec3::Z), 0.15).normalize(), ..Vert::new(at + d * r * s, head).line(0.8) }
        });
    }
    /// Short hair in layers: all locks start at the crown, the upper ones end earlier and stand off more.
    fn layers(&mut self, l: f32) {
        let flat = LAYER * self.p.hair.volume - FLAT - 0.004;
        for (via, n, a0, len, width, flick, weight, lift) in [(0.50, 8, 80.0, 0.31, 0.27, 0.55, 1.0, 0.000), (0.63, 8, 62.0, 0.31, 0.27, 1.30, 0.7, 0.006), (0.77, 7, 52.0, 0.28, 0.24, 2.00, 0.4, 0.006)] {
            for i in 0..n {
                let a = lerp(a0, 360.0 - a0, (i as f32 + 0.5) / n as f32) + self.wiggle(8.0);
                let f = Fall { len: len * l * (1.0 + self.wiggle(0.18)), flick: flick * (1.0 + self.wiggle(0.25)), weight, bow: self.wiggle(0.9), lift: flat + lift, ..Default::default() };
                let (b, w) = (a + self.wiggle(6.0), width * (1.0 + self.wiggle(0.15)));
                let path = self.comb(Self::deg(a, 0.985), Self::deg(b, via), f);
                // a lock whose bare tip comes out of the layer would be a loose chip
                let layer = LAYER * self.p.hair.volume;
                let free = path.0.windows(2).filter(|w| { let d = w[1] - MID; let e = d.normalize_or(Vec3::Z); d.length() - (e * self.egg).length() > layer + 0.006 }).map(|w| w[0].distance(w[1])).sum::<f32>();
                if via > 0.7 && free < 0.14 {
                    continue;
                }
                let c = self.clump(path, w, 0);
                (c.taper, c.thick) = (if via > 0.8 { 0.9 } else { 0.62 }, w * 0.24);
            }
        }
    }
    /// Hair that stands up all around: every lock starts at the crown and leaves the head in a straight point.
    fn spikes(&mut self, l: f32) {
        // where it leaves, how many, from which angle on, how far out and up it points, length, width
        for (via, n, a0, out, up, len, width, lift) in [(0.48, 8, 84.0, 0.35, -0.55, 0.24, 0.26, 0.050), (0.60, 9, 66.0, 0.70, -0.15, 0.26, 0.25, 0.052), (0.74, 9, 50.0, 0.90, 0.25, 0.26, 0.23, 0.052), (0.87, 9, 20.0, 0.80, 0.70, 0.25, 0.20, 0.050), (0.955, 6, 0.0, 0.55, 1.10, 0.22, 0.17, 0.048)] {
            for i in 0..n {
                let a = lerp(a0, 360.0 - a0, (i as f32 + 0.5) / n as f32) + self.wiggle(7.0);
                let (from, to) = (Self::deg(a, 0.985), Self::deg(a, via + self.wiggle(0.015)));
                let (o, d) = (self.on(from), self.on(to));
                let along = (d * o.dot(d) - o).normalize_or(d);
                let dir = (along * 0.8 + d * out + Vec3::Z * up + along.cross(d) * self.wiggle(0.22)).normalize();
                let f = Fall { len: len * l * (1.0 + self.wiggle(0.16)), weight: 0.12, bow: self.wiggle(0.35), lift, dir: Some(dir), ..Default::default() };
                let path = self.comb(from, to, f);
                let w = width * (1.0 + self.wiggle(0.14));
                let c = self.clump(path, w, 0);
                (c.taper, c.root, c.thick) = (0.80, 0.85, w * 0.42);
            }
        }
    }
    /// Combed back from the hairline between two angles, falling at the back.
    fn combed_back(&mut self, a1: f32, n: usize, f: Fall) {
        for layer in 0..2 {
            for i in 0..n {
                let a = lerp(-a1, a1, (i as f32 + 0.5 * layer as f32 + 0.25) / n as f32);
                let side = (a.abs() / a1).powf(1.3);
                let z = self.hairline(a.to_radians()) + 0.012;
                let to = a.signum() * lerp(172.0, 142.0, side);
                let via = Self::deg(to, lerp(0.70, 0.40, side));
                let g = Fall { len: f.len * (1.0 + self.wiggle(0.12)) * lerp(1.0, 0.75, side), lift: f.lift * lerp(1.15, 0.62, side) * (1.0 + 0.16 * layer as f32), bow: self.wiggle(0.15), ..f };
                let path = self.comb(Self::deg(a, z), via, g);
                let w = if layer == 0 { 2.2 / n as f32 } else { 0.095 };
                let c = self.clump(path, w, 0);
                (c.root, c.taper, c.thick) = (0.32, 0.5, w * 0.30);
                if layer == 1 {
                    c.line = 0.6;
                }
            }
        }
    }
    /// A thick curl like a corkscrew.
    fn corkscrew(&mut self, at: Vec3, dir: Vec3, len: f32, r: f32, group: usize) {
        let path = self.fall(at, dir, Fall { len, weight: 1.2, lift: 0.05 + r * 0.8, ..Default::default() });
        // the core gives the bones and closes the gaps
        let c = self.clump((path.clone(), 0.0), r * 0.9, group);
        (c.thick, c.line, c.root) = (r * 0.45, 0.0, 0.8);
        self.curls.push((path, r, group));
    }
    /// Beard and moustache. They are made of locks like the hair, on the lower face.
    pub fn beard(mut self, rig: &mut Rig) -> Shape {
        let kind = self.p.hair.beard;
        let (mz, mw) = (self.h.mouth_z, self.h.mouth_w);
        let l = self.p.hair.length.clamp(0.6, 1.6);
        if matches!(kind, Beard::None | Beard::Stubble) {
            return self.shape;
        }
        let on = |w: &Self, a: f32, z: f32, out: f32| w.side_at(a.to_radians(), z, out);
        if kind != Beard::Moustache {
            let (wide, len, n) = match kind { Beard::Goatee => (20.0, 0.07, 5), Beard::Short => (92.0, 0.025, 15), Beard::Full => (94.0, 0.13, 15), _ => (92.0, 0.42, 15) };
            let len = len * l;
            for layer in 0..2 {
                for i in 0..n {
                    let t = (i as f32 + 0.5 * layer as f32) / (n - 1) as f32;
                    let a = lerp(-wide, wide, t.min(1.0));
                    let s = a.abs() / 92.0;
                    // from below the lip around the mouth up to the ear
                    let top = lerp(mz - 0.036, 0.46, smoothstep(0.12, 1.0, s).powf(0.8)) + if (0.18..0.5).contains(&s) { 0.012 } else { 0.0 } + self.wiggle(0.014) * smoothstep(0.2, 0.5, s);
                    let low = self.h.bare(a.to_radians(), 0.0, 0.0).z;
                    let mut path: Vec<Vec3> = (0..6).map(|k| on(&self, a, lerp(top, low + 0.012, k as f32 / 5.0), lerp(-0.004, 0.020 + 0.012 * layer as f32, smoothstep(0.0, 0.6, k as f32 / 5.0)))).collect();
                    let end = *path.last().unwrap();
                    let own = len * lerp(1.0, 0.45, s) * (1.0 + self.wiggle(0.15));
                    let away = vec3(end.x, end.y, 0.0).normalize_or(Vec3::NEG_Y);
                    let steps = 6;
                    for k in 1..=steps {
                        let t = k as f32 / steps as f32;
                        // to the middle and down
                        path.push(end + (away * (0.10 * t - 0.16 * t * t) + vec3(-end.x * 0.55 * t, 0.0, -t) * 1.0) * own.max(0.02));
                    }
                    let w = lerp(0.085, 0.105, s) * if kind == Beard::Goatee { 0.8 } else { 1.0 };
                    let c = self.clump((path, 1.0), w, 0);
                    (c.root, c.taper, c.thick, c.line) = (0.38, 0.55, 0.020, if layer == 0 { 0.8 } else { 0.55 });
                }
            }
        }
        // three locks to each side
        let big = if kind == Beard::Short { 0.75 } else { 1.0 };
        for s in [1.0f32, -1.0] {
            for (i, (x1, drop)) in [(mw * 1.05, 0.020), (mw * 1.35, 0.036), (mw * 0.72, 0.012)].into_iter().enumerate() {
                let path: Vec<Vec3> = (0..=8)
                    .map(|k| {
                        let t = k as f32 / 8.0;
                        let x = lerp(0.004, x1, t);
                        let z = mz + 0.040 + 0.006 * (PI * t).sin() - (drop + 0.016) * t * t * if matches!(kind, Beard::Full | Beard::Long) { 1.5 } else { 1.0 };
                        let p = self.h.front(x, z);
                        vec3(p.x * s, p.y - 0.014 * (PI * (0.1 + 0.8 * t)).sin() - 0.003 * i as f32, p.z)
                    })
                    .collect();
                let c = self.clump((path, 1.0), 0.034 * big, 0);
                (c.root, c.taper, c.thick, c.line) = (0.6, 0.35, 0.014 * big, 0.6);
            }
        }
        self.finish(rig)
    }

    pub fn build(mut self, rig: &mut Rig, tie_mat: u16) -> Shape {
        let hair = self.p.hair.clone();
        let l = hair.length;
        let vol = hair.volume;
        let chibi = if self.p.style == Style::Chibi { 0.72 } else { 1.0 };
        // where hair to the waist ends, in heads
        let waist = ((self.body.chin.z - self.body.spine[1].z) / self.body.head + 0.55).min(3.4) * if chibi < 1.0 { 0.9 } else { 1.0 };
        let long = waist * l;
        use HairStyle::*;
        if hair.style == Bald {
            return self.shape;
        }
        if hair.style != Afro {
            match hair.style {
                Buzz => self.cap(0.014, |_| 0.0),
                // the sides are shaved up to here
                Undercut | ShavedSides => self.cap(0.012, |a| lerp(lerp(0.72, 0.80, smoothstep(24.0, 52.0, a)), 0.70, smoothstep(60.0, 160.0, a))),
                Mohawk => self.cap(0.012, |_| 2.0),
                PonyTail | SidePony | Bun | LowBun | Braid | TwinTails | HighTwinTails | TwinBraids | TwinBuns | Ringlets => self.cap(0.050, |_| 0.0),
                _ => self.cap(LAYER * vol, |_| 0.0),
            }
        }
        let lift = LAYER * vol - FLAT - 0.003;
        let base = Fall { lift, ..Default::default() };
        match hair.style {
            Bald | Buzz => {}
            Bob | Hime | LongStraight | Wavy | HalfUp => {
                let (len, wave, tip, groups) = match hair.style {
                    Bob => (0.42 * l, 0.0, -0.55, 0),
                    Wavy => (long * 0.80, 0.045, 0.0, 7),
                    Hime => (long * 1.05, 0.0, 0.0, 7),
                    HalfUp => (long * 0.72, 0.012, 0.1, 7),
                    _ => (long, 0.022, 0.05, 7),
                };
                let groups = if len > 0.6 { groups } else { 0 };
                let f = move |a: f32| {
                    let k = (a - 180.0).abs() / 100.0;
                    Fall { len: len * (1.0 - 0.10 * k * k), flick: tip, wave, waves: len * 1.6, back: if len > 0.6 { 1.0 } else { 0.0 }, ..base }
                };
                // an inner layer in the shade, then the outer one
                let inner = if hair.mix == "inner" && hair.color2.is_some() { self.mat2 } else { self.mat };
                let first = self.clumps.len();
                let from = if hair.style == Bob { 82.0 } else { 108.0 };
                self.around(8, from + 8.0, 0.50, 0.330, 0.25, groups, move |a| Fall { len: f(a).len * 0.97, lift: lift * 0.55, ..f(a) });
                self.clumps[first..].iter_mut().for_each(|c| { c.mat = inner; c.line = 0.5 });
                self.around(9, from - 6.0, 0.66, 0.330, 0.35, groups, f);
                self.fringe();
                match hair.style {
                    Hime => self.locks(0.56 * l.sqrt(), 0.135, true, 0),
                    Bob => self.locks(0.40 * l, 0.105, false, 0),
                    _ => self.locks(if len > 0.9 { 0.95 } else { 0.6 } * l.sqrt(), 0.105, false, if len > 0.6 { groups + 1 } else { 0 }),
                }
                if hair.style == HalfUp {
                    let at = self.skull(self.on(Self::deg(180.0, 0.80)), 0.075);
                    self.gather(Self::deg(180.0, 0.80), 7, 62.0, 100.0, 0.10, 0.062);
                    self.gather(Self::deg(180.0, 0.80), 7, -100.0, -62.0, 0.10, 0.062);
                    self.tail(at, vec3(0.0, 1.0, -0.2), 5, Fall { len: 0.55 * l, flick: 0.1, ..base }, 0.09, 0.07, groups + 3);
                    self.tie(at, vec3(0.0, 1.0, -0.1), 0.045, tie_mat);
                }
            }
            Messy => {
                self.layers(l);
                self.fringe();
                self.locks(0.22 * l, 0.095, false, 0);
            }
            Short | Swept | Curly => {
                let m = match hair.style { Curly => 0.7, Swept => 0.45, _ => 0.35 };
                let wave = if hair.style == Curly { 0.030 } else { 0.0 };
                let l2 = l * if hair.style == Curly { 1.35 } else { 1.0 };
                let f = move |a: f32| {
                    let back = 1.0 - ((a - 180.0).abs() / 90.0).min(1.0);
                    Fall { len: (0.13 + 0.17 * back) * l2, flick: 0.12 + 0.35 * m, wave, waves: 1.6, weight: 0.9, ..base }
                };
                self.around(7, 76.0, 0.55, 0.350, m, 0, move |a| Fall { lift: lift * 0.6, ..f(a) });
                self.around(7, 70.0, 0.66, 0.350, m, 0, f);
                // a top layer that ends higher up
                self.around(6, 74.0, 0.80, 0.300, m, 0, move |a| Fall { len: f(a).len * 1.1, flick: 0.35 + 0.35 * m, lift: lift * 1.08, weight: 0.8, ..f(a) });
                if hair.style == Swept && self.p.hair.fringe == Fringe::Open {
                    self.back_swept(0.9);
                }
                self.fringe();
                self.locks(0.22 * l2, 0.085, false, 0);
            }
            Spiky => {
                self.spikes(l);
                self.fringe();
                self.locks(0.20 * l, 0.085, false, 0);
            }
            LongSpiky => {
                // three layers of wedges, the longest below
                for (n, z, len, width, flick, lift) in [(8, 0.50, 0.74, 0.34, 0.35, 0.035), (7, 0.60, 0.50, 0.32, 0.55, 0.075), (7, 0.70, 0.30, 0.28, 0.75, 0.11)] {
                    for i in 0..n {
                        let t = (i as f32 + 0.5) / n as f32;
                        let a = lerp(80.0, 280.0, t) + self.wiggle(5.0);
                        let side = ((a - 180.0).abs() / 100.0).min(1.0);
                        let f = Fall { len: long * len * lerp(1.0, 0.62, side * side) * (1.0 + self.wiggle(0.16)), weight: 0.75, flick: flick + self.wiggle(0.15), bow: self.wiggle(0.30), lift: lift * vol, ..Default::default() };
                        let path = self.comb(Self::deg(a, 0.985), Self::deg(a, z), f);
                        let c = self.clump(path, width, 1 + (t * 5.0) as usize);
                        (c.taper, c.thick, c.root) = (0.75, width * 0.26, 0.4);
                    }
                }
                self.spikes(l * 1.05);
                self.fringe();
                self.locks(0.42 * l, 0.095, false, 0);
            }
            SweptBack => {
                self.around(7, 112.0, 0.42, 0.270, 0.3, 0, move |_| Fall { len: 0.15 * l, flick: 0.25, lift: lift * 0.6, ..base });
                self.combed_back(98.0, 9, Fall { len: 0.24 * l, flick: 0.45, weight: 0.8, lift: 0.095 * vol, ..base });
                self.fringe();
            }
            SidePart => {
                let f = move |a: f32| {
                    let back = 1.0 - ((a - 180.0).abs() / 90.0).min(1.0);
                    Fall { len: (0.05 + 0.13 * back) * l, flick: 0.05, weight: 1.1, lift: lift * 0.75, ..Default::default() }
                };
                self.around(9, 74.0, 0.56, 0.290, 0.15, 0, move |a| Fall { lift: lift * 0.5, ..f(a) });
                self.around(9, 70.0, 0.66, 0.300, 0.15, 0, f);
                self.fringe();
                self.locks(0.12 * l, 0.075, false, 0);
            }
            Undercut => {
                self.back_swept(l);
                self.fringe();
            }
            ShavedSides => {
                // from the far edge over the top to the character's right
                for (i, y) in [0.955f32, 0.90, 0.965, 0.90, 0.95, 0.90].into_iter().enumerate() {
                    let from = lerp(24.0, 160.0, i as f32 / 5.0);
                    for k in 0..2 {
                        let to = -lerp(38.0, 140.0, (i as f32 + 0.5 * k as f32) / 5.5);
                        let f = Fall { len: (0.34 + 0.05 * k as f32) * l * (1.0 + self.wiggle(0.12)), flick: 0.10, weight: 1.0, bow: 0.10 + self.wiggle(0.15), lift: (0.065 + 0.012 * k as f32) * vol, ..Default::default() };
                        let path = self.comb(Self::deg(from, y - 0.10), Self::deg(to, 0.70), f);
                        let w = [0.230, 0.130][k];
                        let c = self.clump(path, w, 0);
                        (c.root, c.taper, c.thick, c.line) = (0.8, 0.45, w * 0.32, [1.0, 0.6][k]);
                    }
                }
                self.fringe();
            }
            Mohawk => {
                for i in 0..11 {
                    // over the crown from the forehead to the nape
                    let t = i as f32 / 10.0;
                    let k = lerp(-52f32, 122.0, t).to_radians();
                    let d = vec3(0.0, k.sin(), k.cos());
                    for s in [0.0f32, 1.0, -1.0] {
                        let len = lerp(0.24, 0.40, (PI * (t * 0.85 + 0.12)).sin()) * l * (1.0 - 0.12 * s.abs() + self.wiggle(0.08));
                        let at = MID + d * self.egg + Vec3::X * 0.028 * s;
                        let dir = (d + vec3(0.10 * s, 0.30, 0.12)).normalize();
                        let bow = self.wiggle(0.08);
                        let path = self.fall(at - d * 0.02, dir, Fall { len, weight: 0.05, lift: 0.0, bow, ..Default::default() });
                        let c = self.clump((path, 0.0), 0.150, 0);
                        (c.root, c.taper, c.thick) = (0.9, 0.6, 0.045);
                        c.core = Some(at - vec3(s * 0.2, 0.0, 0.0));
                    }
                }
            }
            Afro => {
                let r = 0.60 + 0.12 * vol * l.sqrt();
                let head = Skin::one(b::HEAD);
                let seed = self.rng.next_u32();
                let (cols, rows) = (72, 36);
                let mat = self.mat;
                let mid = MID + vec3(0.0, 0.055, 0.075);
                let pts: Vec<Vec<Vert>> = (0..rows)
                    .map(|i| {
                        (0..cols)
                            .map(|c| {
                                let a = c as f32 / cols as f32 * TAU;
                                let t = i as f32 / (rows - 1) as f32;
                                // from the hairline out to a ball that hangs over it a little
                                let edge = self.side_at(a, self.hairline(wrap(a)), 0.0);
                                let way = edge - mid;
                                let low = way.z.atan2(way.truncate().length());
                                let (sn, cs) = lerp(low - 0.10 * (1.0 - a.cos()), FRAC_PI_2, t.powf(0.92)).sin_cos();
                                let d = vec3(a.sin() * cs, -a.cos() * cs, sn);
                                let bump = (noise(d * 6.0, seed).abs() * 0.8 + noise(d * 13.0, seed + 1).abs() * 0.5) * 0.085 * smoothstep(1.0, 0.90, t) - 0.03;
                                let ball = mid + d * vec3(0.94, 1.0, 0.96) * (r + bump);
                                let p = if i == 0 { edge - (edge - MID).normalize_or(Vec3::Z) * 0.012 } else { edge.lerp(ball, smoothstep(-0.02, 0.13, t).powf(0.7)) };
                                Vert::new(p, head)
                            })
                            .collect()
                    })
                    .collect();
                let ids: Vec<Vec<u32>> = pts.into_iter().map(|r| r.into_iter().map(|v| self.shape.vert(v)).collect()).collect();
                self.shape.net(&ids, true, mat, |u, v| vec2(u, 0.35 + 0.25 * v));
            }
            TwinTails | HighTwinTails | TwinBraids | TwinBuns | Ringlets => {
                let (ang, high) = match hair.style { TwinBraids => (128.0, 0.40), HighTwinTails => (122.0, 0.94), Ringlets => (112.0, 0.72), _ => (118.0, 0.86) };
                // hair is drawn from the parting to both sides
                for s in [1.0f32, -1.0] {
                    let to = Self::deg(ang * s, high);
                    for (a, z) in [(172.0, 0.965), (160.0, 0.90), (170.0, 0.76), (176.0, 0.60), (174.0, 0.44), (170.0, 0.30), (150.0, 0.24), (128.0, 0.30), (110.0, 0.44), (92.0, 0.54), (76.0, 0.60), (64.0, 0.70), (52.0, 0.80), (30.0, 0.93), (90.0, 0.975)] {
                        let path = self.comb(Self::deg(a * s, z), to, Fall { len: 0.0, lift: 0.050, ..Default::default() });
                        let c = self.clump(path, 0.125, 0);
                        (c.root, c.taper, c.line, c.thick) = (0.7, 0.35, 0.7, 0.030);
                    }
                    let at = self.skull(self.on(to), 0.055);
                    let out = vec3(s * 0.75, 0.45, 0.35);
                    match hair.style {
                        TwinBuns => {
                            self.knot(at + out.normalize() * 0.085, vec3(0.115, 0.115, 0.115), out);
                            self.tie(at + out.normalize() * 0.005, out, 0.060, tie_mat);
                        }
                        TwinBraids => {
                            let g = if s > 0.0 { 1 } else { 2 };
                            let start = at + vec3(0.02 * s, 0.0, -0.02);
                            let path = self.fall(start, vec3(0.45 * s, -0.55, -0.7).normalize(), Fall { len: 1.15 * l * chibi, lift: 0.075, ..Default::default() });
                            self.plait(&path, 0.062, g);
                            let end = *path.last().unwrap();
                            let d = (end - path[path.len() - 3]).normalize();
                            self.tie(end, d, 0.034, tie_mat);
                            self.tail(end, d, 4, Fall { len: 0.16, lift: 0.02, ..Default::default() }, 0.055, 0.03, g);
                        }
                        Ringlets => {
                            let g = if s > 0.0 { 1 } else { 2 };
                            self.corkscrew(at + out * 0.02, vec3(0.55 * s, -0.10, -0.5).normalize(), 0.95 * l * chibi, 0.125, g);
                            self.corkscrew(at + vec3(0.02 * s, 0.10, -0.02), vec3(0.30 * s, 0.55, -0.6).normalize(), 0.72 * l * chibi, 0.105, g + 2);
                            self.tie(at + out.normalize() * 0.01, out, 0.055, tie_mat);
                        }
                        _ => {
                            let g = if s > 0.0 { 1 } else { 2 };
                            self.tail(at + out.normalize() * 0.02, out, 9, Fall { len: long * 0.95 * chibi, weight: 0.85, flick: 0.10, bow: 0.05 * s, lift: 0.08, wave: 0.012, waves: 1.3, ..Default::default() }, 0.135, 0.125, g);
                            self.tie(at + out.normalize() * 0.01, out, 0.052, tie_mat);
                        }
                    }
                }
                self.fringe();
                self.locks(0.62 * l.sqrt(), 0.095, false, if matches!(hair.style, TwinTails | HighTwinTails) { 3 } else { 0 });
            }
            PonyTail | SidePony | Bun | LowBun | Braid => {
                let (ang, high) = match hair.style { SidePony => (118.0, 0.52), Braid => (180.0, 0.34), Bun => (180.0, 0.945), LowBun => (180.0, 0.42), _ => (180.0, 0.80) };
                let tie = Self::deg(ang, high);
                self.gather(tie, 25, 56.0, 304.0, 0.150, 0.048);
                for a in [40.0f32, 75.0, 110.0, 250.0, 285.0, 320.0, 0.0] {
                    let path = self.comb(Self::deg(a, if a == 0.0 { 0.90 } else { 0.93 }), tie, Fall { len: 0.0, lift: 0.056, ..Default::default() });
                    let c = self.clump(path, 0.165, 0);
                    (c.root, c.taper, c.line, c.thick) = (0.7, 0.35, 0.7, 0.032);
                }
                let at = self.skull(self.on(tie), 0.055);
                let out = self.on(tie);
                match hair.style {
                    Bun | LowBun => {
                        let (dir, r) = if hair.style == Bun { (vec3(0.0, 0.42, 0.91), vec3(0.165, 0.160, 0.140)) } else { (vec3(0.0, 0.95, -0.3), vec3(0.150, 0.130, 0.100)) };
                        self.knot(at + dir * 0.095, r * vol, dir);
                        self.tie(at + dir * 0.005, dir, 0.085, tie_mat);
                    }
                    Braid => {
                        let path = self.fall(at, vec3(0.0, 0.5, -1.0).normalize(), Fall { len: long * 0.95, lift: 0.09, ..Default::default() });
                        self.plait(&path, 0.082, 1);
                        let end = *path.last().unwrap();
                        let d = (end - path[path.len() - 3]).normalize();
                        self.tie(end, d, 0.040, tie_mat);
                        self.tail(end, d, 5, Fall { len: 0.22, lift: 0.03, ..Default::default() }, 0.07, 0.04, 1);
                    }
                    _ => {
                        let dir = if hair.style == SidePony { vec3(0.6, 0.15, -0.6) } else { (out + vec3(0.0, 0.2, 0.55)).normalize() };
                        self.tail(at + dir.normalize() * 0.02, dir, 11, Fall { len: long * if hair.style == SidePony { 0.62 } else { 0.86 } * chibi, weight: 0.80, flick: 0.12, lift: 0.07, ..Default::default() }, 0.140, 0.125, 1);
                        self.tie(at + dir.normalize() * 0.012, dir, 0.056, tie_mat);
                    }
                }
                self.fringe();
                self.locks(0.52 * l.sqrt(), 0.090, false, 0);
            }
        }
        // one that does not lie down
        if matches!(hair.style, Bob | Hime | LongStraight | Wavy | HalfUp | PonyTail | SidePony | Braid | TwinTails | HighTwinTails | Messy | Short) {
            let s = if self.p.seed % 2 == 0 { 1.0f32 } else { -1.0 };
            // not for everybody
            if self.p.seed % 3 == 1 {
                let (from, to, len, width, up) = ((-14.0 * s, 0.985), (30.0 * s, 0.975), 0.36, 0.034, 1.10);
                let d = self.on(Self::deg(to.0, to.1));
                let f = Fall { len, weight: 0.75, flick: 0.15, bow: -1.5 * s, dir: Some((vec3(d.x * 0.9, d.y * 0.6, 0.0) + Vec3::Z * up).normalize()), lift: lift * 0.45, ..Default::default() };
                let path = self.comb(Self::deg(from.0, from.1), Self::deg(to.0, to.1), f);
                let c = self.clump(path, width, 0);
                (c.root, c.taper, c.thick) = (0.7, 0.6, width * 0.7);
            }
        }
        if hair.ahoge && !matches!(hair.style, Buzz | Afro | Mohawk) {
            let f = Fall { len: 0.30, weight: 0.75, bow: 0.5, dir: Some(vec3(0.18, -0.30, 1.0).normalize()), lift: 0.05, ..Default::default() };
            let path = self.comb(Self::deg(180.0, 0.985), Self::deg(20.0, 0.985), f);
            let c = self.clump(path, 0.062, 0);
            c.thick = 0.018;
            c.root = 0.6;
        }
        if hair.color2.is_some() && hair.mix == "streaks" {
            let m = self.mat2;
            self.clumps.iter_mut().enumerate().filter(|(i, _)| i % 5 == 2).for_each(|(_, c)| c.mat = m);
        }
        if hair.color2.is_some() && hair.mix == "half" {
            let m = self.mat2;
            self.clumps.iter_mut().filter(|c| c.path[c.path.len() / 2].x < 0.0).for_each(|c| c.mat = m);
        }
        self.finish(rig)
    }
    /// The long top of an undercut or slicked hair, combed back.
    fn back_swept(&mut self, l: f32) {
        for (i, a) in [-50.0f32, -31.0, -12.0, 7.0, 26.0, 46.0].iter().enumerate() {
            let to = 180.0 - a * 1.35;
            let f = Fall { len: 0.16 * l * (1.0 + self.wiggle(0.15)), flick: 0.35, lift: 0.040, weight: 0.8, ..Default::default() };
            let z = self.hairline(a.to_radians()) + 0.010;
            let path = self.comb(Self::deg(*a, z), Self::deg(if *a < 0.0 { to - 360.0 } else { to }, 0.80), f);
            let c = self.clump(path, 0.235, 0);
            (c.root, c.taper, c.thick) = (0.8, 0.40, 0.056 + 0.006 * (i % 3) as f32);
        }
    }

    /// Bones for what swings, then all clumps as surfaces.
    fn finish(mut self, rig: &mut Rig) -> Shape {
        let k = self.body.head;
        let chin = self.body.chin;
        let world = |p: Vec3| p * k + chin;
        let light = self.p.faces.is_some();
        let mut groups = self.clumps.iter().map(|c| c.group).max().unwrap_or(0);
        if light && groups > 4 {
            // neighbours swing together
            let one = |g: usize| if g == 0 { 0 } else { 1 + (g - 1) * 4 / groups };
            self.clumps.iter_mut().for_each(|c| c.group = one(c.group));
            self.curls.iter_mut().for_each(|c| c.2 = one(c.2));
            groups = 4;
        }
        let mut chains: Vec<Vec<u16>> = vec![vec![]];
        for g in 1..=groups {
            let own: Vec<&Clump> = self.clumps.iter().filter(|c| c.group == g).collect();
            if own.is_empty() {
                chains.push(vec![]);
                continue;
            }
            let long = own.iter().map(|c| Path::line(c.path.clone()).length() * (1.0 - c.lies)).fold(0.0, f32::max);
            let n = if light { ((long / 0.75).round() as usize).clamp(1, 3) } else { ((long / 0.42).round() as usize).clamp(2, 6) };
            let pts: Vec<Vec3> = (0..=n)
                .map(|i| {
                    let t = i as f32 / n as f32;
                    let sum: Vec3 = own.iter().map(|c| Path::line(c.path.clone()).at(c.lies + (1.0 - c.lies) * t)).sum();
                    world(sum / own.len() as f32)
                })
                .collect();
            chains.push(rig.chain(&format!("Hair{g}_"), b::HEAD, &pts, Some(Swing { stiffness: 0.9, drag: 0.42, gravity: 0.18, radius: 0.03 * k, limit: 0.0 })));
        }
        let head = Skin::one(b::HEAD);
        let clumps = std::mem::take(&mut self.clumps);
        for c in &clumps {
            let path = Path::line(c.path.clone());
            let len = path.length();
            let rows = if light { ((len / 0.105).ceil() as usize).clamp(5, 20) } else { ((len / 0.066).ceil() as usize).clamp(8, 32) };
            let cols = if light { 4 } else { 8 };
            let u0 = self.rng.range(0.02, 0.80);
            // the light sits a little higher or lower on every lock
            let shift = self.rng.range(-0.030, 0.030);
            // where the clump leaves the head, for the shine and the colour of the tips
            let v_leave = self.height_uv(path.at(c.lies)).min(0.62);
            let mut up_last = Vec3::ZERO;
            let mut ring: Vec<Vec<u32>> = vec![];
            let mut vs = vec![];
            for r in 0..rows {
                let t = r as f32 / (rows - 1) as f32;
                let (p, d) = (path.at(t), path.dir(t));
                let from = c.core.map_or(vec3(0.0, 0.03, p.z.clamp(0.35, 0.62)), |c| vec3(c.x * 0.2, c.y * 0.2, p.z));
                let up = p - from;
                let mut up = (up - d * up.dot(d)).normalize_or(d.any_orthonormal_vector());
                if up_last != Vec3::ZERO {
                    up = (up * 0.45 + up_last * 0.55 - d * (up * 0.45 + up_last * 0.55).dot(d)).normalize_or(up);
                }
                up_last = up;
                let side = d.cross(up);
                // width: grows from the root, full in the middle, runs out in a point
                let grow = lerp(c.root, 1.0, smoothstep(0.0, 0.42, t));
                let start = lerp(0.86, 0.22, c.taper);
                let run = if c.blunt { 1.0 - 0.12 * smoothstep(0.8, 1.0, t) } else { let f = ((t - start) / (1.0 - start)).clamp(0.0, 1.0); (1.0 - f.powf(1.62)).max(0.0) };
                let w = c.width * 0.5 * grow * run.max(0.015);
                // what lies on the head is flat, what hangs free is round
                let flat = c.core.is_none();
                let thick = if flat { (c.thick * 0.40).clamp(0.010, FLAT) } else { c.thick };
                let th = thick * grow.sqrt() * (0.25 + 0.75 * run) * if c.blunt && t > 0.97 { 0.6 } else { 1.0 } * run.max(0.02).powf(0.3);
                let skin = if c.group == 0 { head } else { hang(head, &chains[c.group], ((t - c.lies) / (1.0 - c.lies)).max(0.0)) };
                // below the ears it looks to the side and not to the ground
                let d = p - MID;
                let egg = vec3(d.x, d.y, if d.z < 0.0 { d.z * 0.12 } else { d.z }).normalize_or(Vec3::Z);
                // a spike that stands off the head is lit on its own
                let off = (p - MID).length() - (egg * self.egg).length();
                let soft = if flat { lerp(0.90, 0.72, smoothstep(0.10, 0.26, off)) } else { 0.5 };
                let v = if t < c.lies || c.lies >= 1.0 { self.height_uv(p) } else { v_leave * (1.0 - (t - c.lies) / (1.0 - c.lies)) };
                vs.push(v + shift * bell((v - 0.69) / 0.16));
                ring.push(
                    (0..cols)
                        .map(|i| {
                            // five places outside, four inside: a flat crescent
                            let a = i as f32 / cols as f32 * TAU;
                            let (sn, cs) = a.sin_cos();
                            let y = if sn > 0.0 { sn * th } else { sn * th * 0.25 } - cs * cs * w * if flat { w * 1.1 + 0.05 } else { 0.32 };
                            let q = p + side * cs * w + up * y;
                            let real = (up * (sn * 1.1 + 0.55) + side * cs * 0.8).normalize();
                            let n = real.lerp(egg, soft).normalize_or(real);
                            let line = c.line * smoothstep(0.02, 0.30, t);
                            self.shape.vert(Vert { n, ..Vert::new(q, skin).line(line) })
                        })
                        .collect(),
                );
            }
            for r in 0..rows - 1 {
                for i in 0..cols {
                    let j = (i + 1) % cols;
                    let u = |i: usize| u0 + 0.16 * (0.5 - 0.5 * (i as f32 / cols as f32 * TAU).cos());
                    let v = [ring[r][i], ring[r][j], ring[r + 1][j], ring[r + 1][i]];
                    self.shape.quad(v, [vec2(u(i), vs[r]), vec2(u(j), vs[r]), vec2(u(j), vs[r + 1]), vec2(u(i), vs[r + 1])], c.mat);
                }
            }
            self.shape.cap(&ring[0], false, c.mat, vec2(u0, vs[0]), Vec3::ZERO);
            self.shape.cap(ring.last().unwrap(), true, c.mat, vec2(u0, vs[rows - 1]), Vec3::ZERO);
        }
        for (path, r, group) in std::mem::take(&mut self.curls) {
            let line = Path::line(path);
            let len = line.length();
            let turns = (len / (r * 1.25)).round();
            let rows = (turns * if light { 5.0 } else { 9.0 }) as usize;
            let mut x = Vec3::X;
            let frames: Vec<(Vec3, Vec3, Vec3)> = (0..=rows)
                .map(|i| {
                    let t = i as f32 / rows as f32;
                    let d = line.dir(t);
                    x = (x - d * x.dot(d)).normalize_or(d.any_orthonormal_vector());
                    (line.at(t), x, d.cross(x))
                })
                .collect();
            let (mat, chain) = (self.mat, chains[group].clone());
            self.shape.sheet(if light { 7 } else { 18 }, rows + 1, true, mat, |u, v| vec2(0.2 + 0.3 * u, 0.62 - 0.55 * v), |u, v| {
                let (p, x, y) = frames[(v * rows as f32).round() as usize];
                let a = -u * TAU;
                // one ridge that winds around, steep on its lower side
                let k = (u + v * turns).rem_euclid(1.0);
                let ridge = 0.66 + 0.40 * smoothstep(0.0, 0.16, k) * (1.0 - k).powf(0.55);
                let slim = smoothstep(0.0, 0.10, v) * (1.0 - v.powf(2.2)).max(0.02).powf(0.6) * lerp(1.0, 0.72, v);
                let o = x * a.cos() + y * a.sin();
                Vert::new(p + o * r * ridge * slim, hang(head, &chain, v))
            });
        }
        let (by, egg) = (presses(self.p), self.egg);
        if !by.is_empty() {
            self.shape.all(|v| v.p = press(v.p, &by, egg));
        }
        self.shape
    }
}
