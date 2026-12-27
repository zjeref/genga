//! Clips for what has neither arms nor four legs: plants, snakes, fish, spiders.

use super::*;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Plant,
    Snake,
    Fish,
    Spider,
}
/// A leg of a spider: hip, knee, and what is below; it touches the ground at `tip`.
struct Limb {
    bones: Vec<usize>,
    side: f32,
    tip: Vec3,
    /// which of the two groups it steps with
    turn: bool,
}
pub struct Other {
    pub tree: Tree,
    pub fps: f32,
    form: Form,
    /// the bone that carries everything else
    body: usize,
    limbs: Vec<Limb>,
    /// along the body, from the front to the end of the tail
    front: f32,
    long: f32,
}
const MOVES: [(Form, &[(&str, &str)]); 4] = [
    (Form::Plant, &[("sway", "in a light wind"), ("gust", "one strong blast"), ("hit", "is shaken")]),
    (Form::Snake, &[("idle", "lies in curves, the head moves"), ("crawl", "every part goes where the head went"), ("attack", "draws back and strikes"), ("hit", "jerks back"), ("die", "turns over")]),
    (Form::Fish, &[("idle", "stands in the water"), ("swim", ""), ("attack", "darts ahead"), ("hit", "jerks aside"), ("die", "turns over")]),
    (Form::Spider, &[("idle", "waits, feels with a leg"), ("crawl", "four and four legs"), ("attack", "rears up and strikes"), ("hit", "crouches back"), ("die", "falls on its back, the legs curl up")]),
];

fn plain(n: &str) -> String {
    n.to_lowercase().chars().take_while(|c| c.is_alphabetic()).collect()
}
fn ramp(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Some number between -1 and 1 that belongs to a bone.
fn chance(i: usize, k: u32) -> f32 {
    let x = (i as f32 * 12.9898 + k as f32 * 78.233).sin() * 43758.547;
    2.0 * (x - x.floor()) - 1.0
}
/// The curve through values at times.
fn along(p: &[(f32, f32)], t: f32) -> f32 {
    let i = p.partition_point(|k| k.0 <= t);
    if i == 0 { return p[0].1 }
    let Some(b) = p.get(i) else { return p[p.len() - 1].1 };
    p[i - 1].1 + (b.1 - p[i - 1].1) * ramp(p[i - 1].0, b.0, t)
}

impl Other {
    pub fn new(doc: &Doc, name: &str, kind: AssetKind, fps: f32) -> Result<Other> {
        let tree = Tree::new(doc, name, None)?;
        let n = tree.rest.len();
        let names: Vec<String> = (0..n).map(|b| plain(tree.bone_name(b))).collect();
        let starts: Vec<usize> = (0..n).filter(|b| names[*b] == "leg" && tree.parent[*b].is_none_or(|p| names[p] != "leg")).collect();
        let ends = |b: usize| [tree.rest[b].at, tree.tail[b]];
        let own: Vec<usize> = (0..n).filter(|b| Some(*b) != tree.root).collect();
        let span = |k: usize| { let v: Vec<f32> = own.iter().flat_map(|b| ends(*b)).map(|p| p[k]).collect(); (v.iter().copied().fold(f32::MAX, f32::min), v.iter().copied().fold(f32::MIN, f32::max)) };
        let (y0, y1) = span(1);
        let form = if kind == AssetKind::Plant { Form::Plant } else if starts.len() >= 4 { Form::Spider } else {
            let (x, z) = (span(0), span(2));
            let thin = (x.1 - x.0).max(tree.size).max(z.1 - z.0);
            if y1 - y0 < 1.2 * (z.1 - z.0) { Form::Plant } else if names.iter().any(|n| n == "fin") || y1 - y0 < 4.5 * thin { Form::Fish } else { Form::Snake }
        };
        let body = if form == Form::Spider { tree.parent[starts[0]].unwrap_or(starts[0]) } else { *tree.order.iter().find(|b| Some(**b) != tree.root).unwrap_or(&0) };
        let mut limbs: Vec<Limb> = starts.iter().map(|b| {
            let mut bones = vec![*b];
            while let Some(c) = tree.next(*bones.last().unwrap()) { bones.push(c) }
            let end = tree.tail[*bones.last().unwrap()];
            Limb { bones, side: if end.x < 0.0 { -1.0 } else { 1.0 }, tip: end, turn: false }
        }).filter(|l| l.bones.len() >= 2).collect();
        // neighbours on a side and across step in turn
        for side in [1.0, -1.0] {
            let mut v: Vec<&mut Limb> = limbs.iter_mut().filter(|l| l.side == side).collect();
            v.sort_by(|a, b| a.tip.y.total_cmp(&b.tip.y));
            for (i, l) in v.into_iter().enumerate() { l.turn = (i % 2 == 0) == (side > 0.0) }
        }
        if form == Form::Spider && limbs.len() < 4 { return Err(Error::invalid(format!("the legs of \"{name}\" need two bones each: leg1.L, leg1_1.L; asset.rig makes them"))) }
        let mut tree = tree;
        tree.leg_bones = limbs.iter().flat_map(|l| l.bones.iter().copied()).chain([body]).collect();
        Ok(Other { tree, fps, form, body, limbs, front: y0, long: (y1 - y0).max(1e-3) })
    }
    pub fn names(&self) -> &'static [(&'static str, &'static str)] {
        MOVES.iter().find(|m| m.0 == self.form).unwrap().1
    }
    pub fn make(&self, name: &str) -> Result<Vec<Take>> {
        let n = name.trim().to_lowercase().replace([' ', '-'], "_");
        let n = match (self.form, &*n) {
            (Form::Plant, "idle" | "wind") => "sway",
            (Form::Fish, "walk" | "run" | "crawl" | "move") => "swim",
            (Form::Snake | Form::Spider, "walk" | "run" | "swim" | "slither" | "move") => "crawl",
            (_, "death") => "die",
            (_, n) => n,
        };
        if !self.names().iter().any(|m| m.0 == n) { return Err(Error::not_found("move", name, self.names().iter().map(|m| m.0))) }
        Ok(vec![match self.form { Form::Plant => self.plant(n), Form::Spider => self.spider(n), _ => self.long_one(n) }])
    }
    fn take(&self, name: &str, seconds: f32, loops: bool, marks: &[(f32, &str)], f: impl Fn(f32) -> Frame) -> Take {
        let n = (seconds * self.fps).round().max(4.0) as usize;
        let marks = marks.iter().map(|(u, w)| Beat { at: (u * n as f32).round(), what: w.to_string() }).collect();
        let mut t = Take { name: name.into(), frames: (0..=n).map(|i| f(i as f32 / n as f32)).collect(), loops, marks, notes: vec![] };
        if loops { t.close(); }
        t
    }

    fn plant(&self, name: &str) -> Take {
        let t = &self.tree;
        // the wind comes from the front and from its left
        let wind = vec3(-0.75, 0.66, 0.0);
        let over = Vec3::Z.cross(wind).normalize();
        let depth = |b: usize| { let (mut b, mut d) = (b, 0.0f32); while let Some(p) = t.parent[b].filter(|p| Some(*p) != t.root) { b = p; d += 1.0 } d };
        let trunk: Vec<bool> = (0..t.rest.len()).map(|b| { let n = plain(t.bone_name(b)); n.starts_with("stem") || n.starts_with("trunk") }).collect();
        let stems = trunk.iter().filter(|x| **x).count().max(1) as f32;
        // `lean` = the whole thing in degrees, `shake` = leaves and twigs
        let pose = |lean: f32, shake: &dyn Fn(usize, f32) -> f32| {
            let mut f = t.still();
            for b in 0..t.rest.len() {
                if Some(b) == t.root { continue }
                let d = (t.tail[b] - t.rest[b].at).normalize_or(Vec3::Z);
                if trunk[b] { t.turn(&mut f, b, Quat::from_axis_angle(over, (lean / stems).to_radians())); continue }
                let far = depth(b);
                // it nods around the level line across itself, and turns with the wind
                let level = Vec3::Z.cross(d).try_normalize().unwrap_or(over);
                let (a, c) = (shake(b, far), shake(b + 97, far));
                let give = (lean * 0.35 * (1.0 - d.dot(wind).abs())).to_radians();
                t.turn(&mut f, b, Quat::from_axis_angle(over, give) * Quat::from_axis_angle(level, a.to_radians()) * Quat::from_axis_angle(d, (0.8 * c).to_radians()));
            }
            f
        };
        let slow = (t.size * t.scale).sqrt().clamp(0.7, 2.2);
        match name {
            "sway" => self.take(name, 3.2 * slow, true, &[], |u| {
                let wave = |k: f32, a: f32| (TAU * (k * u + a)).sin();
                pose(4.0 + 5.0 * wave(1.0, 0.0) + 1.8 * wave(2.0, 0.17), &|b, far| {
                    let a = 0.09 * far + 0.12 * chance(b, 1);
                    let quick = 3.0 + (2.0 * chance(b, 2)).round();
                    (4.0 + 1.4 * far) * wave(1.0, -a) + (1.5 + 1.1 * far) * wave(quick, chance(b, 3)) * (0.7 + 0.3 * wave(1.0, -a))
                })
            }),
            "gust" => self.take(name, 2.6 * slow, false, &[], |u| {
                let ring = |u: f32| if u < 0.0 { 0.0 } else if u < 0.3 { ramp(0.0, 0.3, u) } else { (-(u - 0.3) * 5.5).exp() * ((u - 0.3) * 17.0).cos() };
                let end = 1.0 - ramp(0.85, 1.0, u);
                pose(30.0 * ring(u) * end, &|b, far| (20.0 * ring(u - 0.03 * far) + 8.0 * chance(b, 1) * (40.0 * u + 6.0 * chance(b, 2)).sin() * ramp(0.02, 0.2, u) * (1.0 - ramp(0.3, 0.9, u))) * end)
            }),
            _ => self.take(name, 1.1 * slow, false, &[(0.04, "hurt")], |u| {
                let ring = |u: f32| if u < 0.0 { 0.0 } else { ramp(0.0, 0.06, u) * (-u * 5.0).exp() * (u * 26.0).cos() };
                let end = 1.0 - ramp(0.8, 1.0, u);
                pose(16.0 * ring(u) * end, &|b, far| 20.0 * ring(u - 0.03 * far - 0.02 * chance(b, 1).abs()) * end)
            }),
        }
    }

    /// Snakes and fish: a body along the ground or the water; `at` gives the turns of the piece that lies `l` (0 = nose,
    /// 1 = end of the tail) from the front: to its left, up, and around itself; degrees.
    fn bent(&self, at: &dyn Fn(f32) -> [f32; 3], fins: f32, place: Vec3) -> Frame {
        let t = &self.tree;
        let mut f = t.still();
        let mut j = t.joints(&f);
        for &b in &t.order {
            if Some(b) == t.root { continue }
            let mid = (t.rest[b].at + t.tail[b]) / 2.0;
            let l = ((mid.y - self.front) / self.long).clamp(0.0, 1.0);
            let [side, up, roll] = at(l);
            let n = plain(t.bone_name(b));
            let q = Quat::from_rotation_z(side.to_radians()) * Quat::from_rotation_x(-up.to_radians()) * Quat::from_rotation_y(roll.to_radians());
            let own = if n == "fin" || n == "pectoral" { Quat::from_rotation_y((fins * (mid.x).signum()).to_radians()) } else { Quat::IDENTITY };
            t.aim(&mut f, &mut j, b, q * own);
        }
        f.moved = vec![(self.body, place)];
        f
    }
    fn long_one(&self, name: &str) -> Take {
        let t = &self.tree;
        let long = self.long;
        let slow = (long * t.scale).sqrt().clamp(0.45, 2.0);
        let snake = self.form == Form::Snake;
        let anchor = (0..t.rest.len()).filter(|b| Some(*b) != t.root).min_by(|a, b| { let l = |b: usize| ((t.rest[b].at.y - self.front) / long - 0.66).abs(); l(*a).total_cmp(&l(*b)) }).unwrap_or(self.body);
        // the track of a snake: it lies still while the snake runs along it
        let (wave, wide) = (0.5 * long, 0.075 * long);
        let track = |y: f32| wide * (TAU * y / wave).sin();
        let slope = |y: f32| (wide * TAU / wave * (TAU * y / wave).cos()).atan().to_degrees();
        // along the ground a curved body is shorter
        let short = { let s = TAU * wide / wave; 1.0 / (1.0 + 0.25 * s * s) };
        let curves = |u: f32, much: f32, lift: &dyn Fn(f32) -> f32, place: Vec3| {
            let y = |l: f32| wave * u + l * long * short;
            let calm = |l: f32| much * (0.25 + 0.75 * ramp(0.0, 0.22, l));
            // the body lies along the track: to its left where the track goes there on the way back
            let f = self.bent(&|l| [-slope(y(l)) * calm(l), lift(l), 0.0], 0.0, Vec3::ZERO);
            // the part of the body that never leaves the ground lies on the track
            let j = t.joints(&f);
            let l = ((t.rest[anchor].at.y - self.front) / long).clamp(0.0, 1.0);
            let to = vec3(track(y(l)) * calm(l), t.rest[anchor].at.y - (1.0 - short) * l * long, t.rest[anchor].at.z);
            Frame { moved: vec![(self.body, to - j[anchor].at + place)], ..f }
        };
        let swim = |u: f32, much: f32, k: f32| move |l: f32| much * (3.0 + 24.0 * l * l) * (TAU * (k * u - 0.85 * l)).sin();
        let front = |v: f32, l: f32| v * (1.0 - ramp(0.0, 0.42, l));
        match (name, snake) {
            ("crawl", _) => {
                self.take(name, 1.15 * slow, true, &[], |u| {
                    let mut f = curves(-u, 1.0, &|_| 0.0, Vec3::ZERO);
                    f.at = vec3(0.0, -wave * u, 0.0);
                    f
                })
            }
            ("idle", true) => self.take(name, 3.4, true, &[], |u| curves(0.15, 1.15, &|l| front(16.0 + 4.0 * (TAU * u).sin(), l) - 34.0 * (1.0 - ramp(0.0, 0.1, l)), Vec3::X * 0.01 * long * (TAU * u).sin())),
            ("attack", true) => self.take(name, 1.0 * slow.max(0.7), false, &[(0.5, "hit")], |u| {
                let back = along(&[(0.0, 0.0), (0.36, 1.0), (0.42, 1.0), (0.5, -0.9), (0.62, -0.7), (1.0, 0.0)], u);
                let rise = along(&[(0.0, 0.0), (0.36, 46.0), (0.5, 12.0), (0.62, 8.0), (1.0, 0.0)], u);
                curves(0.15, 1.15 + 0.9 * back, &|l| front(16.0 + rise, l) - (34.0 + 0.8 * rise) * (1.0 - ramp(0.0, 0.1, l)), Vec3::Y * 0.09 * long * back)
            }),
            ("hit", true) => self.take(name, 0.6, false, &[(0.1, "hurt")], |u| {
                let k = along(&[(0.0, 0.0), (0.14, 1.0), (0.4, -0.35), (0.7, 0.1), (1.0, 0.0)], u);
                curves(0.15, 1.15 + 0.6 * k, &|l| front(16.0 + 30.0 * k, l) - 34.0 * (1.0 - ramp(0.0, 0.1, l)), Vec3::Y * 0.05 * long * k)
            }),
            ("die", true) => self.take(name, 1.6, false, &[(0.08, "hurt"), (0.75, "fall")], |u| {
                let writhe = along(&[(0.0, 0.0), (0.1, 1.0), (0.3, -0.8), (0.5, 0.7), (0.75, 0.0)], u);
                let over = ramp(0.35, 0.78, u);
                let f = curves(0.15 + 0.12 * writhe, 1.15 - 0.4 * over, &|l| front(16.0 * (1.0 - over) + 30.0 * writhe.max(0.0), l) * (1.0 - over), Vec3::ZERO);
                // around itself, on the ground
                let mut g = f.clone();
                let was = t.joints(&g);
                let mut j = was.clone();
                for &b in t.order.iter().filter(|b| Some(**b) != t.root) {
                    let d = (t.carry(&was, b, t.tail[b]) - was[b].at).normalize_or(Vec3::Y);
                    let q = Quat::from_axis_angle(d, (165.0 * over).to_radians()) * t.turned(&was, b);
                    t.aim(&mut g, &mut j, b, q);
                }
                let low = t.lowest(&j, |_| true);
                g.moved[0].1.z -= low.min(0.0);
                g
            }),
            // fish
            ("idle", false) => self.take(name, 2.4, true, &[], |u| { let s = swim(u, 0.35, 1.0); self.bent(&|l| [s(l), 1.5 * (TAU * u).sin(), 0.0], 16.0 * (TAU * 2.0 * u).sin(), Vec3::Z * 0.012 * long * (TAU * u).cos()) }),
            ("swim", _) => self.take(name, 0.62 * slow.max(0.6), true, &[], |u| {
                let s = swim(u, 1.0, 1.0);
                let mut f = self.bent(&|l| [s(l), 0.0, 3.0 * (TAU * u).sin()], 10.0 + 6.0 * (TAU * u).sin(), Vec3::X * 0.02 * long * (TAU * u).cos());
                f.at = vec3(0.0, -0.75 * long * u, 0.0);
                f
            }),
            ("attack", false) => self.take(name, 0.8, false, &[(0.45, "hit")], |u| {
                let d = along(&[(0.0, 0.0), (0.3, -0.18), (0.45, 0.6), (0.6, 0.62), (1.0, 0.0)], u);
                let s = swim(2.0 * u, 1.5 * (PI * u).sin(), 1.0);
                self.bent(&|l| [s(l), 0.0, 0.0], 30.0 * (PI * u).sin(), Vec3::NEG_Y * d * long)
            }),
            ("hit", false) => self.take(name, 0.6, false, &[(0.1, "hurt")], |u| {
                let k = along(&[(0.0, 0.0), (0.14, 1.0), (0.42, -0.4), (0.7, 0.12), (1.0, 0.0)], u);
                self.bent(&|l| [k * (50.0 * l - 25.0), 0.0, 14.0 * k], 30.0 * k, vec3(0.08 * k, 0.1 * k, 0.0) * long)
            }),
            _ => self.take(name, 2.0, false, &[(0.06, "hurt"), (0.8, "fall")], |u| {
                let over = ramp(0.2, 0.85, u);
                let s = swim(1.5 * u, 0.8 * (1.0 - over), 1.0);
                let mid = Vec3::Z * t.rest[self.body].at.z;
                let f = self.bent(&|l| [s(l) + 8.0 * over * l, 0.0, 172.0 * over], 24.0 * over, Vec3::Z * 0.12 * long * over);
                let _ = mid;
                f
            }),
        }
    }

    /// The body somewhere, its feet somewhere else.
    fn stand(&self, place: Vec3, turn: Quat, feet: &dyn Fn(usize, &Limb) -> Vec3, curl: f32) -> Frame {
        let t = &self.tree;
        let mut f = t.still();
        f.moved = vec![(self.body, place)];
        let mut j = t.joints(&f);
        t.aim(&mut f, &mut j, self.body, turn);
        for (i, l) in self.limbs.iter().enumerate() {
            let (a, b) = (l.bones[0], l.bones[1]);
            let third = l.bones.get(2).copied();
            let ankle = third.map_or(l.tip, |c| t.rest[c].at);
            let hip = t.rest[a].at;
            let flat = |v: Vec3| v.with_z(0.0).normalize_or(Vec3::X * l.side);
            // with the feet in the air the legs go along with the body
            let goal = feet(i, l);
            let body = j[self.body].turn * t.rest[self.body].turn.inverse();
            let out_rest = flat(l.tip - hip);
            let out = if curl > 0.0 { body * out_rest } else { flat(goal - j[a].at) };
            let spin = if curl > 0.0 { body } else { Quat::from_rotation_arc(out_rest, out) };
            let inward = Quat::from_axis_angle(spin * Vec3::Z.cross(out_rest), (95.0 * curl).to_radians());
            let low = inward * spin;
            let up = if curl > 0.0 { body * Vec3::Z } else { Vec3::Z };
            t.reach(&mut f, &mut j, [a, b], ankle, goal - low * (l.tip - ankle), Vec3::Z + out_rest * 0.2, up + out * 0.2);
            if let Some(c) = third { t.aim(&mut f, &mut j, c, low) }
        }
        f
    }
    fn spider(&self, name: &str) -> Take {
        let t = &self.tree;
        let high = t.rest[self.body].at.z.max(0.05 * t.size);
        let wide = self.limbs.iter().map(|l| (l.tip - t.rest[l.bones[0]].at).truncate().length()).sum::<f32>() / self.limbs.len() as f32;
        let slow = (wide * t.scale / 0.3).sqrt().clamp(0.5, 1.8);
        let ahead = |l: &Limb| l.tip.y < self.limbs.iter().filter(|o| o.side == l.side).map(|o| o.tip.y).fold(f32::MAX, f32::min) + 1e-4;
        let turn = |x: f32, y: f32, z: f32| Quat::from_rotation_z(z.to_radians()) * Quat::from_rotation_y(y.to_radians()) * Quat::from_rotation_x(x.to_radians());
        let rest = |_: usize, l: &Limb| l.tip;
        match name {
            "crawl" => {
                let (duty, stroke) = (0.56, 0.55 * wide);
                let way = stroke / duty;
                let mut take = self.take(name, 0.5 * slow, true, &[], |u| {
                    let feet = |i: usize, l: &Limb| {
                        let v = (u - if l.turn { 0.5 } else { 0.0 } + 0.03 * chance(i, 5)).rem_euclid(1.0);
                        let (y, z) = if v < duty { (v / duty - 0.5, 0.0) } else { let w = (v - duty) / (1.0 - duty); (0.5 - ramp(0.0, 1.0, w), (PI * w).sin()) };
                        l.tip + vec3(0.0, y * stroke, z * 0.3 * high.max(0.4 * wide))
                    };
                    let mut f = self.stand(vec3(0.012 * wide * (TAU * u).sin(), 0.0, 0.05 * high * (TAU * 2.0 * u).cos()), turn(1.5 * (TAU * 2.0 * u + 0.6).sin(), 2.0 * (TAU * u).sin(), 2.5 * (TAU * u).cos()), &feet, 0.0);
                    f.at = vec3(0.0, -way * u, 0.0);
                    f
                });
                for (at, what) in [(0.0, "step"), (0.5, "step")] { take.marks.push(Beat { at: (at * (take.frames.len() - 1) as f32).round(), what: what.into() }) }
                take
            }
            "idle" => self.take(name, 3.0, true, &[], |u| {
                let tap = |a: f32| { let w = (u - a) / 0.16; if (0.0..1.0).contains(&w) { (PI * w).sin() } else { 0.0 } };
                let feet = |_: usize, l: &Limb| if ahead(l) { let k = if l.side > 0.0 { tap(0.2) + tap(0.38) } else { tap(0.66) }; l.tip + vec3(0.0, -0.2 * wide * k, 0.4 * high * k) } else { l.tip };
                self.stand(Vec3::Z * 0.05 * high * (TAU * 2.0 * u).sin(), turn(1.5 * (TAU * 2.0 * u).sin(), 0.0, 2.0 * (TAU * u).sin()), &feet, 0.0)
            }),
            "attack" => self.take(name, 0.9 * slow.max(0.8), false, &[(0.46, "hit")], |u| {
                let rear = along(&[(0.0, 0.0), (0.32, 1.0), (0.38, 1.0), (0.46, -0.4), (0.6, -0.3), (1.0, 0.0)], u);
                let go = along(&[(0.0, 0.0), (0.32, -0.25), (0.46, 0.4), (0.6, 0.36), (1.0, 0.0)], u);
                let feet = |_: usize, l: &Limb| if ahead(l) { l.tip + vec3(-0.12 * wide * l.side * rear.max(0.0), -0.35 * wide * go.max(0.0) * 2.0, 1.5 * high * rear.max(0.0)) } else { l.tip };
                self.stand(vec3(0.0, -go * wide, 0.35 * high * rear), turn(-24.0 * rear, 0.0, 0.0), &feet, 0.0)
            }),
            "hit" => self.take(name, 0.6, false, &[(0.1, "hurt")], |u| {
                let k = along(&[(0.0, 0.0), (0.14, 1.0), (0.45, 0.5), (1.0, 0.0)], u);
                self.stand(vec3(0.05 * wide * k, 0.25 * wide * k, -0.45 * high * k), turn(-8.0 * k, 9.0 * k, 7.0 * k), &rest, 0.0)
            }),
            _ => self.take(name, 1.4, false, &[(0.06, "hurt"), (0.55, "fall")], |u| {
                let up = along(&[(0.0, 0.0), (0.1, 0.1), (0.32, 1.0), (0.55, 0.0)], u);
                let over = ramp(0.1, 0.55, u);
                let curl = ramp(0.3, 0.95, u);
                let q = turn(0.0, 176.0 * over, 0.0);
                let hang = t.rest[self.body].at;
                // the back is as high above the ground as it was below the belly
                let thick = t.bulk[self.body].map_or(0.5 * high, |b| b.1.z);
                let z = hang.z + 1.2 * high * up + (thick.min(hang.z) - hang.z) * over;
                let place = vec3(0.35 * wide * over, 0.0, z - hang.z);
                let feet = |_: usize, l: &Limb| {
                    let from = l.tip - hang;
                    // drawn up over the belly
                    let drawn = vec3(from.x * (1.0 - 0.62 * curl), from.y * (1.0 - 0.5 * curl), from.z * (1.0 + 0.1 * curl) - 0.25 * wide * curl);
                    let carried = hang + place + q * drawn;
                    l.tip.lerp(carried, ramp(0.08, 0.2, u))
                };
                let f = self.stand(place, q, &feet, (curl * 0.6).max(if u > 0.14 { 0.01 } else { 0.0 }));
                let low = t.lowest(&t.joints(&f), |_| true);
                Frame { moved: vec![(self.body, place - Vec3::Z * low.min(0.0))], ..f }
            }),
        }
    }
}
