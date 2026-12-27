//! Things to wear besides clothes: on the head and the face, around the neck, bags, belts, swords.
//! Everything on the head is measured in heads (chin 0, crown 1), the rest in metres.

use super::{body::*, geo::*, hair::scalp, outfit::*, rig::*, spec::*};
use genga_core::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// How far hats sit off the skull: hair is pressed flat below them.
const HAT: f32 = 0.092;
/// Height of the edge in front and behind.
fn line_of(a: Accessory) -> [f32; 2] {
    use Accessory::*;
    match a { Cap => [0.735, 0.53], Beanie => [0.690, 0.42], Hat | StrawHat | WitchHat => [0.745, 0.64], _ => [0.705, 0.60] }
}
/// Height of a slanted line around the head.
pub fn slant([front, back]: [f32; 2], y: f32) -> f32 {
    lerp(front, back, ((y + 0.42) / 0.88).clamp(0.0, 1.0))
}
/// Where something holds the hair down.
#[derive(Clone, Copy)]
pub enum Press {
    /// everything above this line
    Above([f32; 2]),
    /// a band along the line, half its width
    Ring([f32; 2], f32),
    /// from ear to ear over the top at this y
    Arc(f32, f32),
}
pub fn presses(p: &Person) -> Vec<Press> {
    use Accessory::*;
    p.accessories
        .iter()
        .filter_map(|a| match a.kind {
            Cap | Beanie | Hat | StrawHat | WitchHat => Some(Press::Above(line_of(a.kind))),
            Headband => Some(Press::Ring(line_of(a.kind), 0.035)),
            Hairband => Some(Press::Arc(-0.09, 0.03)),
            Headphones => Some(Press::Arc(0.03, 0.04)),
            _ => None,
        })
        .collect()
}

/// Which way a sheet looks: away from `from`.
fn outward(t: &mut Shape, from: Vec3) {
    let n = t.normals();
    let k: f32 = t.verts.iter().zip(&n).map(|(v, n)| (v.p - from).normalize_or_zero().dot(*n)).sum();
    if k < 0.0 {
        t.flip();
    }
}

impl Tailor<'_> {
    /// Head coordinates to metres.
    fn head(&self, p: Vec3) -> Vec3 {
        p * self.b.head + self.b.chin
    }
    fn slanted(&self, line: [f32; 2], a: f32, out: f32) -> Vec3 {
        // the height depends on y, y on the height
        let mut p = scalp(self.h, a, line[0], out);
        for _ in 0..4 {
            p = scalp(self.h, a, slant(line, p.y), out);
        }
        p
    }
    /// A shape in head coordinates, fixed to the head.
    fn on_head(&self, s: &mut Shape, mut t: Shape) {
        t.all(|v| (v.p, v.skin) = (self.head(v.p), Skin::one(b::HEAD)));
        s.add(&t);
    }
    /// How far clothes stand off the skin around the trunk at a height.
    pub(super) fn worn(&self, z: f32) -> impl Fn(f32) -> f32 + use<> {
        const N: usize = 48;
        let mut far = [0.0f32; N];
        let u = self.b.u;
        let [w, f, bk, y, n] = self.b.torso_row(z);
        for v in self.out.iter().filter(|o| matches!(&*o.0, "Top" | "Bottom" | "Over")).flat_map(|o| &o.1.verts) {
            if (v.p.z - z).abs() > 0.012 * u || v.p.x.abs() > w * 1.5 {
                continue;
            }
            let d = if v.p.y < y { f } else { bk };
            let a = spow(v.p.x / w, n * 0.5).atan2(-spow((v.p.y - y) / d, n * 0.5));
            let q = self.b.torso(a, z, 0.0);
            let off = vec2(v.p.x, v.p.y - y).length() - vec2(q.x, q.y - y).length();
            let i = (a.rem_euclid(TAU) / TAU * N as f32) as usize % N;
            far[i] = far[i].max(off.min(0.05 * u));
        }
        // cloth hangs straight over hollows
        let wide: [f32; N] = std::array::from_fn(|i| (0..5).map(|k| far[(i + N + k - 2) % N]).fold(0.0, f32::max));
        let soft: [f32; N] = std::array::from_fn(|i| (0..5).map(|k| wide[(i + N + k - 2) % N]).sum::<f32>() / 5.0);
        move |a| {
            let t = a.rem_euclid(TAU) / TAU * N as f32;
            let i = t as usize % N;
            lerp(soft[i], soft[(i + 1) % N], t.fract())
        }
    }
    /// A band around the trunk over the clothes.
    pub(super) fn girdle(&self, s: &mut Shape, z: f32, high: f32, thick: f32, mat: u16) {
        let out = self.worn(z);
        s.sheet(64, 6, true, mat, |x, v| vec2(x, v * 0.1), |x, v| {
            let a = x * TAU;
            let (t, o) = [(0.0, -0.5), (0.0, 0.7), (0.15, 1.0), (0.85, 1.0), (1.0, 0.7), (1.0, -0.5)][(v * 5.0).round() as usize];
            let p = self.b.torso(a, z + (t - 0.5) * high, out(a) + o * thick);
            Vert::new(p, self.b.skin_at(p))
        });
    }
    /// A box with rounded edges: middle, half sizes, directions of its width and its depth.
    #[allow(clippy::too_many_arguments)]
    fn case(&self, s: &mut Shape, at: Vec3, half: Vec3, x: Vec3, y: Vec3, round: f32, mat: u16, skin: Skin) {
        let (x, y) = (x.normalize(), y.normalize());
        let z = x.cross(y);
        let mut t = Shape::default();
        let ids = t.sheet(32, 9, true, mat, |u, v| vec2(u, v), |u, v| {
            let (a, k) = (u * TAU, (v - 0.5) * PI);
            let e = round;
            let r = spow(k.cos(), e);
            Vert::new(at + x * spow(a.cos(), e) * r * half.x + y * spow(a.sin(), e) * r * half.y + z * spow(k.sin(), e) * half.z, skin)
        });
        for (i, up) in [(0, false), (8, true)] {
            t.cap(&ids[i], up, mat, vec2(0.5, 0.5), Vec3::ZERO);
        }
        outward(&mut t, at);
        s.add(&t);
    }
    fn cord(&self, s: &mut Shape, pts: &[Vec3], r: Vec2, up: impl Fn(Vec3) -> Vec3, rows: usize, mat: u16, skin: impl Fn(Vec3) -> Skin) {
        let path = Path::new(pts);
        Tube { path: &path, up: &|v| up(path.at(v)), cols: 8, rows, mat }.add(s, |_| r, |v| skin(path.at(v)));
    }

    pub fn accessories(&mut self) {
        for a in self.p.accessories.clone() {
            use Accessory::*;
            let color = |usual: &str| a.color.clone().unwrap_or(usual.into());
            let second = |usual: &str| a.color2.clone().unwrap_or(usual.into());
            let size = a.length.unwrap_or(1.0);
            let mut s = Shape::default();
            let word: String = a.kind.word().split('_').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ");
            match a.kind {
                NeckTie | BowTie | Ribbon => continue,
                Glasses | RoundGlasses | SquareGlasses | Sunglasses => {
                    let mat = self.cloth(&word, &color(if a.kind == RoundGlasses { "#6b4a2c" } else { "#26262e" }), Option::None, Option::None);
                    let lens = if a.kind == Sunglasses { Some(self.cloth("Lenses", &second("#23232b"), Option::None, Option::None)) } else { Option::None };
                    self.glasses(&mut s, a.kind, mat, lens);
                }
                Mask => {
                    let mat = self.cloth(&word, &color("#f7f8fb"), a.color2.as_deref(), a.print);
                    self.mask(&mut s, mat);
                }
                EyePatch => {
                    let mat = self.cloth(&word, &color("#23232b"), Option::None, Option::None);
                    self.eye_patch(&mut s, mat);
                }
                Plaster => {
                    let mat = self.cloth(&word, &color("#f0cfa0"), Option::None, Option::None);
                    let pad = self.cloth("Pad", &second("#fbeed6"), Option::None, Option::None);
                    self.plaster(&mut s, mat, pad);
                }
                Earrings | HoopEarrings => {
                    let mat = self.cloth(&word, &color("#e3b64a"), Option::None, Option::None);
                    for m in [1.0f32, -1.0] {
                        let (at, out) = self.h.lobe();
                        let (at, out) = (self.head(at * vec3(m, 1.0, 1.0)), out * vec3(m, 1.0, 1.0));
                        let k = self.b.head * size;
                        if a.kind == Earrings {
                            self.stud(&mut s, at, out, 0.020 * k, 0.012 * k, mat, Skin::one(b::HEAD));
                        } else {
                            let pts: Vec<Vec3> = (0..=16).map(|i| { let t = i as f32 / 16.0 * TAU; at + vec3(0.0, t.sin(), t.cos() - 1.0) * 0.048 * k }).collect();
                            self.cord(&mut s, &pts, Vec2::splat(0.0065 * k), |_| Vec3::X, 26, mat, |_| Skin::one(b::HEAD));
                        }
                    }
                }
                Cap | Beanie | Hat | StrawHat | WitchHat => {
                    let main = color(match a.kind { Cap => "#c8413a", Beanie => "#3f6f8f", StrawHat => "#ecd08a", Hat => "#8a6a4c", _ => "#33294a" });
                    let mat = self.cloth(&word, &main, a.color2.as_deref(), a.print);
                    let trim = self.cloth("Hat Trim", &second(match a.kind { StrawHat => "#c8413a", WitchHat => "#8a5cc0", Hat => "#3a2a22", _ => &main }), Option::None, Option::None);
                    self.hat(&mut s, a.kind, mat, trim);
                }
                Crown => {
                    let mat = self.cloth(&word, &color("#f0c04a"), Option::None, Option::None);
                    let mut t = Shape::default();
                    t.sheet(60, 5, true, mat, |u, v| vec2(u, v), |u, v| {
                        let k = (u * 10.0).fract();
                        let tip = 1.0 - (2.0 * k - 1.0).abs();
                        let p = scalp(self.h, u * TAU, 0.90, 0.085 + 0.03 * v);
                        Vert::new(p + Vec3::Z * v * (0.06 + 0.11 * (1.0 - tip)), Skin::default())
                    });
                    outward(&mut t, vec3(0.0, 0.02, 0.95));
                    t.thicken(Option::None, |_| 0.012);
                    self.on_head(&mut s, t);
                }
                Headband => {
                    let mat = self.cloth(&word, &color("#d8413a"), a.color2.as_deref(), a.print);
                    self.headband(&mut s, mat);
                }
                Hairband | Headphones => {
                    let big = a.kind == Headphones;
                    let mat = self.cloth(&word, &color(if big { "#2c2f3a" } else { "#d8413a" }), Option::None, Option::None);
                    let y = if big { 0.03 } else { -0.09 };
                    let rx = scalp(self.h, FRAC_PI_2, 0.62, 0.0).x;
                    let pts: Vec<Vec3> = (0..=20)
                        .map(|i| {
                            let f = lerp(-1.75, 1.75, i as f32 / 20.0);
                            let out = if big { 0.118 } else { 0.090 };
                            vec3(f.sin() * (rx + out * 0.8), y + if big { 0.0 } else { 0.14 * smoothstep(0.7, 1.75, f.abs()) }, 0.55 + f.cos() * (0.45 + out + 0.02))
                        })
                        .collect();
                    let path = Path::new(&pts);
                    let mut t = Shape::default();
                    Tube { path: &path, up: &|v| path.at(v) - vec3(0.0, y, 0.5), cols: 10, rows: 34, mat }.add(&mut t, |v| { let k = 1.0 - (2.0 * v - 1.0).abs().powi(6); if big { vec2(0.036, 0.015) } else { vec2(0.030 * k + 0.008, 0.012) } }, |_| Skin::default());
                    self.on_head(&mut s, t);
                    if big {
                        let pad = self.cloth("Pads", &second("#c8413a"), Option::None, Option::None);
                        for m in [1.0f32, -1.0] {
                            let at = self.head(vec3(m * (rx + 0.050), 0.040, 0.415));
                            let k = self.b.head;
                            self.stud(&mut s, at, vec3(m, 0.0, 0.06), 0.112 * k, 0.050 * k, mat, Skin::one(b::HEAD));
                            self.stud(&mut s, at + Vec3::X * m * 0.045 * k, vec3(m, 0.0, 0.06), 0.070 * k, 0.018 * k, pad, Skin::one(b::HEAD));
                        }
                    }
                }
                HairRibbon => {
                    let mat = self.cloth(&word, &color("#d8413a"), a.color2.as_deref(), a.print);
                    let at = self.head(vec3(0.0, 0.16, 1.085));
                    self.bow(&mut s, at, vec3(0.0, -0.75, 0.66), 0.235 * size * self.b.head, 0.0, mat, Skin::one(b::HEAD));
                }
                HairClip => {
                    let mat = self.cloth(&word, &color("#f0c04a"), Option::None, Option::None);
                    for (z, tilt) in [(0.735, 0.10), (0.775, -0.02)] {
                        let pts: Vec<Vec3> = (0..5).map(|i| { let t = i as f32 / 4.0 - 0.5; self.head(scalp(self.h, (44.0 + 17.0 * t * size).to_radians(), z + tilt * t, 0.108)) }).collect();
                        self.cord(&mut s, &pts, vec2(0.0145, 0.008) * self.b.head, |p| p - self.head(vec3(0.0, 0.0, 0.5)), 8, mat, |_| Skin::one(b::HEAD));
                    }
                }
                HairFlower => {
                    let mat = self.cloth(&word, &color("#f08fae"), Option::None, Option::None);
                    let mid = self.cloth("Pollen", &second("#f6d25a"), Option::None, Option::None);
                    let at = scalp(self.h, 60f32.to_radians(), 0.80, 0.115);
                    let out = (at - vec3(0.0, 0.0, 0.5)).normalize();
                    let x = out.any_orthonormal_vector();
                    let y = out.cross(x);
                    let mut t = Shape::default();
                    let r = 0.105 * size;
                    let ids = t.sheet(50, 5, true, mat, |u, v| vec2(u, v), |u, v| {
                        let f = u * TAU;
                        let k = (0.62 + 0.38 * (f * 2.5).cos().abs().powf(0.55)) * r * v.max(0.12);
                        Vert::new(at + (x * f.cos() + y * f.sin()) * k + out * (0.035 * v - 0.02), Skin::default())
                    });
                    t.cap(&ids[0], false, mat, vec2(0.5, 0.5), Vec3::ZERO);
                    outward(&mut t, at - out * 0.4);
                    t.thicken(Option::None, |_| 0.010);
                    self.on_head(&mut s, t);
                    self.stud(&mut s, self.head(at), out, 0.026 * self.b.head * size, 0.02 * self.b.head, mid, Skin::one(b::HEAD));
                }
                CatEars | Horns | Halo => {
                    let mat = self.cloth(&word, &a.color.clone().unwrap_or(match a.kind { Horns => "#e8dcc4".into(), Halo => "#ffe27a".into(), _ => { let c = super::paint::screen(self.p.hair.color); format!("#{:02x}{:02x}{:02x}", (c.x * 255.0) as u8, (c.y * 255.0) as u8, (c.z * 255.0) as u8) } }), Option::None, Option::None);
                    let pink = self.cloth("Inner Ear", &second("#f2a7b0"), Option::None, Option::None);
                    self.on_top(&mut s, a.kind, mat, pink, size);
                }
                Scarf => {
                    let mat = self.cloth(&word, &color("#c8413a"), a.color2.as_deref(), a.print);
                    self.scarf(&mut s, mat, size);
                }
                Choker => {
                    let mat = self.cloth(&word, &color("#23232b"), Option::None, Option::None);
                    let z = lerp(self.b.spine[4].z, self.b.chin.z, 0.30);
                    let u = self.b.u;
                    s.sheet(40, 4, true, mat, |u, v| vec2(u, v), |x, v| { let (t, o) = [(-1.0, -0.3), (-0.9, 1.0), (0.9, 1.0), (1.0, -0.3)][(v * 3.0).round() as usize]; Vert::new(self.b.torso(x * TAU, z + t * 0.0045 * u, o * 0.0016 * u), Skin::one(b::NECK)) });
                }
                Cape => {
                    let mat = self.cloth(&word, &color("#8c2f35"), a.color2.as_deref(), a.print);
                    let clasp = self.cloth("Clasp", &second("#e3b64a"), Option::None, Option::None);
                    self.cape(&mut s, mat, clasp, size);
                }
                Backpack => {
                    let mat = self.cloth(&word, &color("#4a6a52"), a.color2.as_deref(), a.print);
                    let trim = self.cloth("Straps", &second("#3a2f2a"), Option::None, Option::None);
                    self.backpack(&mut s, mat, trim, size);
                }
                SchoolBag | Satchel => {
                    let mat = self.cloth(&word, &color(if a.kind == SchoolBag { "#2b2f45" } else { "#8a5a34" }), a.color2.as_deref(), a.print);
                    let trim = self.cloth("Straps", &second(if a.kind == SchoolBag { "#23232b" } else { "#5a3a24" }), Option::None, Option::None);
                    self.side_bag(&mut s, mat, trim, size);
                }
                Belt | PouchBelt => {
                    let mat = self.cloth(&word, &color("#5a3a24"), Option::None, Option::None);
                    let metal = self.cloth("Buckle", &second("#d8b24e"), Option::None, Option::None);
                    let u = self.b.u;
                    let z = lerp(self.b.spine[0].z, self.b.spine[1].z, 0.45);
                    self.girdle(&mut s, z, 0.020 * u, 0.0035 * u, mat);
                    let out = self.worn(z);
                    let at = self.b.torso(0.0, z, out(0.0) + 0.004 * u);
                    self.case(&mut s, at, vec3(0.013, 0.003, 0.013) * u, Vec3::X, Vec3::NEG_Y, 0.4, metal, self.b.skin_at(at));
                    if a.kind == PouchBelt {
                        for f in [1.15f32, -0.85, -1.5] {
                            let at = self.b.torso(f, z - 0.020 * u, out(f) + 0.014 * u);
                            let o = self.away(at);
                            self.case(&mut s, at, vec3(0.020, 0.012, 0.024) * u, Vec3::Z.cross(o), o, 0.5, mat, Skin::one(b::HIPS));
                            self.case(&mut s, at + Vec3::Z * 0.011 * u + o * 0.002 * u, vec3(0.022, 0.0125, 0.014) * u, Vec3::Z.cross(o), o, 0.45, mat, Skin::one(b::HIPS));
                            self.stud(&mut s, at + o * 0.0145 * u, o, 0.0035 * u, 0.002 * u, metal, Skin::one(b::HIPS));
                        }
                    }
                }
                SwordHip | SwordBack => {
                    let mat = self.cloth(&word, &color("#2a2330"), Option::None, Option::None);
                    let grip = self.cloth("Grip", &second("#8c2f35"), Option::None, Option::None);
                    let metal = self.cloth("Guard", "#d8b24e", Option::None, Option::None);
                    self.sword(&mut s, a.kind == SwordBack, mat, grip, metal, size);
                }
                Gloves => {
                    let mat = self.cloth(&word, &color("#f4f4f6"), a.color2.as_deref(), a.print);
                    self.gloves(&mut s, mat, size);
                }
            }
            self.out.push((word, s));
        }
    }

    fn glasses(&self, s: &mut Shape, kind: Accessory, mat: u16, lens: Option<u16>) {
        let e = self.h.eye;
        let rx = (e.half * 1.16).max(0.100).min(e.x - 0.022);
        let (rz, pow) = match kind { Accessory::SquareGlasses => (rx * 0.74, 0.50), Accessory::Glasses => (rx * 0.80, 0.72), Accessory::Sunglasses => (rx * 0.78, 0.62), _ => (rx * 1.0, 1.0) };
        let mid = vec2(e.x, e.z - 0.012);
        // in front of the lashes and never behind the face
        let y0 = self.h.front(e.x, e.z).y - 0.052;
        let at = |x: f32, z: f32| { let y = y0 + 0.20 * (x.abs() - e.x) + 0.35 * (x.abs() - e.x - 0.06).max(0.0); vec3(x, y.min(self.h.front(x, z).y - 0.014), z) };
        let mut t = Shape::default();
        let put = |t: &mut Shape, pts: &[Vec3], r: Vec2, rows: usize, mat: u16| {
            let path = Path::new(pts);
            Tube { path: &path, up: &|_| Vec3::NEG_Y, cols: 7, rows, mat }.add(t, |_| r, |_| Skin::default());
        };
        for m in [1.0f32, -1.0] {
            let ring: Vec<Vec3> = (0..=40).map(|i| { let a = i as f32 / 40.0 * TAU; at((mid.x + spow(a.cos(), pow) * rx) * m, mid.y + spow(a.sin(), pow) * rz) }).collect();
            put(&mut t, &ring, vec2(0.0085, 0.0085), 48, mat);
            if let Some(l) = lens {
                let mut d = Shape::default();
                let ids = d.sheet(40, 4, true, l, |u, v| vec2(u, v), |u, v| { let a = u * TAU; let k = lerp(1.0, 0.25, v); Vert::new(at((mid.x + spow(a.cos(), pow) * rx * k) * m, mid.y + spow(a.sin(), pow) * rz * k), Skin::default()).line(0.0) });
                d.cap(&ids[3], true, l, Vec2::ZERO, Vec3::ZERO);
                outward(&mut d, Vec3::Y);
                t.add(&d);
            }
            // to the ear
            let side = |z: f32| scalp(self.h, FRAC_PI_2, z, 0.014).x;
            let z = mid.y + rz * 0.35;
            put(&mut t, &[at((mid.x + rx) * m, z), vec3(m * side(0.45), -0.12, z), vec3(m * side(0.45), 0.05, 0.455), vec3(m * side(0.42), 0.10, 0.40)], vec2(0.0085, 0.0065), 14, mat);
        }
        let z = mid.y + rz * 0.30;
        put(&mut t, &[at(-(mid.x - rx), z), at(0.0, z + 0.012) - Vec3::Y * 0.006, at(mid.x - rx, z)], vec2(0.0085, 0.0085), 8, mat);
        self.on_head(s, t);
    }
    /// Over mouth and nose, with loops to the ears.
    fn mask(&self, s: &mut Shape, mat: u16) {
        let h = self.h;
        let mut t = Shape::default();
        let wide = 64f32.to_radians();
        let place = |x: f32, v: f32| {
            let a = x * wide;
            let q = lerp(-0.012, lerp(0.318, 0.285, x.abs().powi(2)), v);
            let nose = h.at(0.0, q).y;
            let p = h.at(a, q);
            // a tent over the nose
            let y = p.y.min(lerp(nose, p.y, (x.abs() / 0.42).min(1.0)));
            let o = vec3(a.sin(), -a.cos(), 0.0) * (0.022 + 0.006 * (v * PI).sin()) + Vec3::NEG_Z * 0.012 * (1.0 - v).powi(3);
            // three pleats
            let pleat = 0.004 * (v * TAU * 3.0).sin() * smoothstep(1.0, 0.7, x.abs());
            vec3(p.x, y, p.z) + o * (1.0 + pleat * 40.0)
        };
        t.sheet(33, 19, false, mat, |u, v| vec2(u, v), |u, v| Vert::new(place(u * 2.0 - 1.0, v), Skin::default()));
        outward(&mut t, vec3(0.0, 0.0, 0.2));
        t.thicken(None, |_| 0.007);
        for m in [1.0f32, -1.0] {
            for (v, z) in [(0.92, 0.45), (0.10, 0.325)] {
                let side = scalp(h, FRAC_PI_2, z, 0.012).x;
                let path = Path::new(&[place(m * 0.98, v), vec3(m * side, -0.06, lerp(place(m, v).z, z, 0.7)), vec3(m * side, 0.045, z)]);
                Tube { path: &path, up: &|_| Vec3::X * m, cols: 6, rows: 10, mat }.add(&mut t, |_| Vec2::splat(0.0055), |_| Skin::default());
            }
        }
        self.on_head(s, t);
    }
    fn eye_patch(&self, s: &mut Shape, mat: u16) {
        let (h, e) = (self.h, self.h.eye);
        let mut t = Shape::default();
        let r = vec2((e.half * 1.18).max(0.115), (e.up + e.down).max(0.13) * 0.80);
        let ids = t.sheet(36, 6, true, mat, |u, v| vec2(u, v), |u, v| {
            let a = u * TAU;
            let k = 1.0 - v * 0.88;
            let q = vec2(-e.x - 0.004 + spow(a.cos(), 0.8) * r.x * k, e.z + spow(a.sin(), 0.8) * r.y * k - 0.02 * k * (1.0 - a.sin()) * 0.3);
            Vert::new(h.front(q.x, q.y) - Vec3::Y * (0.016 + 0.050 * (1.0 - k * k)), Skin::default())
        });
        t.cap(&ids[5], true, mat, Vec2::splat(0.5), Vec3::ZERO);
        outward(&mut t, vec3(-e.x, 0.3, e.z));
        t.thicken(None, |_| 0.008);
        // the strap runs up over the other temple and low around the back
        let z = Table::new(vec![(0.0, [e.z + 0.05]), (0.17, [0.62]), (0.33, [0.66]), (0.55, [0.60]), (0.75, [0.50]), (0.92, [e.z + 0.01]), (1.0, [e.z + 0.03])]);
        let from = -(e.x / 0.40).asin();
        let n = 44;
        let mut own = Shape::default();
        own.sheet(n, 4, true, mat, |u, v| vec2(u, v), |u, v| {
            let a = from + u * TAU;
            let p = scalp(h, a, z.at(u)[0] + (v - 0.5) * 0.024, 0.014 + 0.006 * (v * PI).sin());
            Vert::new(p, Skin::default())
        });
        outward(&mut own, vec3(0.0, 0.03, 0.55));
        own.thicken(None, |_| 0.008);
        t.add(&own);
        self.on_head(s, t);
    }
    fn plaster(&self, s: &mut Shape, mat: u16, pad: u16) {
        let h = self.h;
        let (mid, turn) = (vec2(0.205, 0.262), Vec2::from_angle(0.32));
        let mut t = Shape::default();
        for (half, out, m) in [(vec2(0.062, 0.021), 0.006, mat), (vec2(0.022, 0.016), 0.010, pad)] {
            let mut d = Shape::default();
            let ids = d.sheet(24, 3, true, m, |u, v| vec2(u, v), |u, v| {
                let a = u * TAU;
                let q = mid + turn.rotate(vec2(spow(a.cos(), 0.55) * half.x, spow(a.sin(), 0.55) * half.y) * (1.0 - 0.45 * v));
                Vert::new(h.front(q.x, q.y) - Vec3::Y * out, Skin::default()).line(0.7)
            });
            d.cap(&ids[2], true, m, Vec2::ZERO, Vec3::ZERO);
            outward(&mut d, vec3(0.2, 0.3, 0.26));
            d.thicken(None, |_| 0.012);
            t.add(&d);
        }
        self.on_head(s, t);
    }
    fn hat(&self, s: &mut Shape, kind: Accessory, mat: u16, trim: u16) {
        use Accessory::*;
        let line = line_of(kind);
        let h = self.h;
        let mut t = Shape::default();
        let mid = vec3(0.0, 0.022, 0.62);
        let rim = |a: f32, out: f32| self.slanted(line, a, out);
        match kind {
            Cap | Beanie => {
                let mut d = Shape::default();
                let ids = d.sheet(48, 13, true, mat, |u, v| vec2(u, v), |u, v| {
                    let a = u * TAU;
                    let low = rim(a, HAT);
                    let k0 = ((low.z - 0.55) / 0.45).clamp(-0.6, 1.0).asin();
                    let z = 0.55 + 0.45 * lerp(k0, FRAC_PI_2, v * 0.985).sin();
                    let p = if v == 0.0 { low } else { scalp(h, a, z, HAT + if kind == Beanie { 0.020 } else { 0.004 }) };
                    // caps are higher in front, woollen hats sag behind
                    let up = smoothstep(0.75, 1.0, z) * 0.034;
                    let more = if kind == Cap { vec3(0.0, -0.02, 0.028) * bell(a.sin() * 1.2) * (a.cos() > 0.0) as u8 as f32 * (v * PI).sin() } else { vec3(0.0, 0.05, 0.05) * smoothstep(0.4, 1.0, v) };
                    Vert::new(p + Vec3::Z * up + more, Skin::default())
                });
                d.cap(ids.last().unwrap(), true, mat, Vec2::splat(0.5), Vec3::ZERO);
                outward(&mut d, mid);
                d.thicken(None, |_| 0.010);
                t.add(&d);
                let mut d = Shape::default();
                if kind == Cap {
                    let bend = 56f32.to_radians();
                    d.sheet(21, 8, false, trim, |u, v| vec2(u, v), |u, v| {
                        let k = u * 2.0 - 1.0;
                        let a = k * bend;
                        let p = rim(a, HAT - 0.004);
                        let long = 0.45 * (1.0 - k.abs().powf(2.6)).max(0.0).powf(0.55);
                        Vert::new(p + vec3(0.12 * k * long, -1.0 * long, 0.0) * v + Vec3::Z * (-0.120 * v * long / 0.45 - 0.10 * k * k * v + 0.006), Skin::default())
                    });
                    outward(&mut d, vec3(0.0, -0.5, 0.0));
                    d.thicken(None, |_| 0.012);
                } else {
                    // the folded edge with ribs
                    d.sheet(160, 7, true, trim, |u, v| vec2(u, v), |u, v| {
                        let a = u * TAU;
                        let low = rim(a, HAT);
                        let z = low.z - 0.012 + 0.150 * v;
                        let rib = 0.006 * (a * 40.0).cos();
                        Vert::new(scalp(h, a, z, HAT + 0.018 + 0.016 * (v * PI).sin() + rib), Skin::default()).line(if v == 0.0 || v == 1.0 { 1.0 } else { 0.4 })
                    });
                    outward(&mut d, mid);
                    d.thicken(None, |_| 0.016);
                }
                t.add(&d);
                if kind == Cap {
                    self.stud(s, self.head(scalp(h, 0.0, 1.0, HAT) + Vec3::Z * 0.040), Vec3::Z, 0.028 * self.b.head, 0.014 * self.b.head, trim, Skin::one(b::HEAD));
                }
            }
            _ => {
                let (tall, brim, top) = match kind { StrawHat => (0.44, 0.34, 0.86), WitchHat => (1.10, 0.40, 0.0), _ => (0.45, 0.22, 0.80) };
                let mut d = Shape::default();
                let ids = d.sheet(56, 14, true, mat, |u, v| vec2(u, v), |u, v| {
                    let a = u * TAU;
                    let p = rim(a, HAT);
                    let c = vec3(0.0, 0.022, p.z);
                    if kind == WitchHat {
                        // a cone whose tip falls over
                        let k = (1.0 - v).powf(0.9);
                        let z = tall * v;
                        let lean = vec3(0.16, 0.20, 0.0) * v.powi(3) * 1.6 - Vec3::Z * 0.16 * v.powi(4);
                        let crease = 1.0 + 0.07 * (v * 19.0).sin() * smoothstep(0.2, 0.6, v);
                        return Vert::new(c + (p - c) * k.max(0.03) * crease + Vec3::Z * z + lean, Skin::default());
                    }
                    let wall = (v / 0.62).min(1.0);
                    let roof = ((v - 0.62) / 0.38).max(0.0);
                    let round = if kind == StrawHat { 0.10 } else { 0.03 };
                    // a felt hat has a dent on top
                    let dent = if kind == Hat { -0.09 * (1.0 - (a.sin().abs() * (1.0 - roof)).powi(2)) * smoothstep(0.0, 0.7, roof) } else { 0.0 };
                    let k = lerp(1.0, top, wall) * (1.0 - roof).max(0.02).powf(0.75);
                    Vert::new(c + (p - c) * k + Vec3::Z * (tall * wall + round * (roof * PI * 0.5).sin() + dent), Skin::default())
                });
                d.cap(ids.last().unwrap(), true, mat, Vec2::splat(0.5), Vec3::ZERO);
                outward(&mut d, mid);
                t.add(&d);
                let mut d = Shape::default();
                d.sheet(56, 7, true, mat, |u, v| vec2(u, v), |u, v| {
                    let a = u * TAU;
                    let p = rim(a, HAT - 0.006);
                    let o = vec3(a.sin(), -a.cos(), 0.0);
                    let curl = match kind { Hat => 0.055 * (a.sin().powi(2)) - 0.035 * a.cos().max(0.0), _ => -0.075 + 0.020 * (a * 3.0).sin() };
                    Vert::new(p + o * brim * v + Vec3::Z * curl * v * v, Skin::default())
                });
                outward(&mut d, vec3(0.0, 0.0, -2.0));
                d.thicken(None, |_| 0.014);
                t.add(&d);
                // the ribbon around it
                let mut d = Shape::default();
                d.sheet(56, 4, true, trim, |u, v| vec2(u, v), |u, v| {
                    let a = u * TAU;
                    let p = rim(a, HAT + 0.012);
                    let c = vec3(0.0, 0.022, p.z);
                    let up = 0.085 * v;
                    let k = if kind == WitchHat { (1.0 - up / tall).powf(0.9) + 0.02 } else { lerp(1.0, top, up / tall) };
                    Vert::new(c + (p - c) * k + Vec3::Z * (up + 0.004), Skin::default())
                });
                outward(&mut d, mid);
                d.thicken(None, |_| 0.010);
                t.add(&d);
            }
        }
        self.on_head(s, t);
    }
    fn headband(&mut self, s: &mut Shape, mat: u16) {
        let mut t = Shape::default();
        let line = line_of(Accessory::Headband);
        t.sheet(60, 4, true, mat, |u, v| vec2(u, v), |u, v| {
            let p = self.slanted([line[0] + (v - 0.5) * 0.075, line[1] + (v - 0.5) * 0.075], u * TAU, 0.080 + 0.010 * (v * PI).sin());
            Vert::new(p, Skin::default())
        });
        outward(&mut t, vec3(0.0, 0.02, 0.62));
        t.thicken(None, |_| 0.010);
        self.on_head(s, t);
        // knot and ends behind
        let at = self.head(self.slanted(line, PI, 0.095));
        let k = self.b.head;
        self.stud(s, at, Vec3::Y, 0.040 * k, 0.040 * k, mat, Skin::one(b::HEAD));
        for (i, x) in [0.16f32, -0.10].iter().enumerate() {
            let pts: Vec<Vec3> = (0..=3).map(|j| { let q = j as f32 / 3.0; at + vec3(x * q, 0.05 + 0.13 * q, -0.02 - (0.46 - 0.08 * i as f32) * q) * k }).collect();
            let chain = self.rig.chain(&format!("Band{}_", i + 1), b::HEAD, &pts, Some(Swing { stiffness: 0.5, drag: 0.35, gravity: 0.2, radius: 0.01 * k, limit: 0.0 }));
            let path = Path::new(&pts);
            Tube { path: &path, up: &|_| Vec3::Y, cols: 8, rows: 12, mat }.add(s, |v| vec2(lerp(0.022, 0.040, v), 0.006) * k, |v| hang(Skin::one(b::HEAD), &chain, v));
        }
    }
    fn on_top(&self, s: &mut Shape, kind: Accessory, mat: u16, inner: u16, size: f32) {
        let h = self.h;
        let mut t = Shape::default();
        if kind == Accessory::Halo {
            let pts: Vec<Vec3> = (0..=40).map(|i| { let a = i as f32 / 40.0 * TAU; vec3(a.sin() * 0.26, 0.05 - a.cos() * 0.26, 1.30 + 0.03 * a.cos()) }).collect();
            let path = Path::new(&pts);
            Tube { path: &path, up: &|_| Vec3::Z, cols: 8, rows: 49, mat }.add(&mut t, |_| vec2(0.026, 0.015) * size, |_| Skin::default());
            return self.on_head(s, t);
        }
        for m in [1.0f32, -1.0] {
            let root = scalp(h, (if kind == Accessory::Horns { 34f32 } else { 58.0 }).to_radians() * m, if kind == Accessory::Horns { 0.87 } else { 0.89 }, 0.03);
            let up = if kind == Accessory::Horns { vec3(0.35 * m, -0.45, 0.85) } else { vec3(0.42 * m, -0.06, 0.92) }.normalize();
            if kind == Accessory::Horns {
                let k = 0.24 * size;
                let path = Path::new(&[root, root + up * k * 0.45, root + (up + vec3(0.12 * m, 0.10, 0.25)) * k * 0.85]);
                Tube { path: &path, up: &|_| Vec3::NEG_Y, cols: 12, rows: 12, mat }.add(&mut t, |v| Vec2::splat(0.045 * (1.0 - v).max(0.03).powf(0.8) * size), |_| Skin::default());
                continue;
            }
            // a hollow triangle, open to the front
            let side = vec3(1.0, 0.10 * m, 0.0).normalize();
            let front = side.cross(up).normalize() * if side.cross(up).y > 0.0 { -1.0 } else { 1.0 };
            let (wide, tall) = (0.135 * size, 0.30 * size);
            for (shell, k, out, mt) in [(true, 1.0f32, 0.0, mat), (false, 0.72, 0.020, inner)] {
                let mut d = Shape::default();
                d.sheet(11, 9, false, mt, |u, v| vec2(u, v), |u, v| {
                    let x = u * 2.0 - 1.0;
                    let w = wide * (1.0 - v).max(0.02).powf(0.85) * k;
                    let bow = -0.055 * (1.0 - x * x) * (1.0 - v * 0.7) * size;
                    Vert::new(root + side * x * w + up * (v * tall * k + if shell { 0.0 } else { 0.02 }) + front * (bow + out), Skin::default()).line(if shell { 1.0 } else { 0.0 })
                });
                outward(&mut d, root + front * 3.0);
                if shell {
                    d.flip();
                    d.thicken(None, |_| -0.024);
                } else {
                    d.flip();
                }
                t.add(&d);
            }
        }
        self.on_head(s, t);
    }

    fn scarf(&mut self, s: &mut Shape, mat: u16, size: f32) {
        let u = self.b.u;
        let body = self.b;
        let neck = body.spine[4].z;
        let skin = Skin::one(b::NECK).mix(Skin::one(b::UPPER), 0.6);
        // two turns around the neck
        for (z, out, thick, high, tilt) in [(neck - 0.012 * u, 0.012 * u, 0.0165 * u, 0.017 * u, 0.010), (neck + 0.012 * u, 0.007 * u, 0.0150 * u, 0.0155 * u, -0.007)] {
            let mut t = Shape::default();
            let seed = self.p.seed as u32;
            t.sheet(44, 12, true, mat, |x, v| vec2(x, v), |x, v| {
                let (a, k) = (x * TAU, v * TAU);
                let c = body.torso(a, z, out + thick * 0.55) + Vec3::Z * tilt * u * (a + 0.6).sin();
                let o = vec3(c.x, c.y - 0.01 * u, 0.0).normalize_or(Vec3::Y);
                let fold = 1.0 + 0.12 * (k * 3.0 + a * 1.5).sin() + 0.08 * noise(vec3(a.sin() * 2.0, a.cos() * 2.0, k), seed);
                Vert::new(c + (o * k.cos() * thick + Vec3::Z * k.sin() * high) * fold, skin)
            });
            // closed tube: join the last row to the first
            outward_tube(&mut t, 44, 12, mat);
            s.add(&t);
        }
        // one end in front, one behind
        for (i, (a, long)) in [(0.42f32, 0.25), (PI - 0.35, 0.29)].into_iter().enumerate() {
            let long = long * u * size;
            let z0 = neck - 0.012 * u;
            let n = 5;
            let pts: Vec<Vec3> = (0..=n)
                .map(|j| {
                    let z = z0 - long * j as f32 / n as f32;
                    let q = body.torso(a, z, 0.0);
                    let far = self.worn(z)(a);
                    let top = body.torso(a, neck - 0.03 * u, 0.018 * u);
                    // hangs straight down from the roll, in front of the clothes
                    let y = if i == 0 { (q.y - far - 0.012 * u).min(top.y) } else { (q.y + far + 0.012 * u).max(top.y) };
                    vec3(top.x * 0.9, y, z)
                })
                .collect();
            let chain = self.rig.chain(&format!("Scarf{}_", i + 1), b::UPPER, &pts[1..], Some(Swing { stiffness: 0.8, drag: 0.4, gravity: 0.25, radius: 0.012 * u, limit: 0.0 }));
            let path = Path::new(&pts);
            let up = if i == 0 { Vec3::NEG_Y } else { Vec3::Y };
            Tube { path: &path, up: &|_| up, cols: 12, rows: 18, mat }.add(s, |v| vec2(lerp(0.019, 0.027, v), 0.0055) * u, |v| hang(Skin::one(b::UPPER), &chain, ((v - 0.2) / 0.8).max(0.0)));
        }
        for (bone, x) in [("UpperChest", 0.4), ("UpperChest", -0.4)] {
            let [w, _, _, y, _] = body.torso_row(body.pit);
            let r = body.torso_row(body.pit)[1] * 1.1;
            self.rig.collider(bone, vec3(x * w, y, body.pit), vec3(x * w, y, body.spine[2].z), r, |s| s.starts_with("Scarf"));
        }
    }

    /// A cloak on the back that starts around the neck and lies over the shoulders.
    fn cape(&mut self, s: &mut Shape, mat: u16, clasp: u16, size: f32) {
        let u = self.b.u;
        let body = self.b;
        let neck = body.spine[4].z;
        let end = lerp(body.knee.z, body.ankle.z, 0.45);
        let hem = lerp(body.cap, end, size.clamp(0.3, 1.1));
        let reach = body.shoulder.x + 0.026 * u * body.fat;
        let seed = self.p.seed as u32;
        // k: -1 the character's right edge .. 1 left
        let place = |k: f32, v: f32| -> Vec3 {
            let a0 = PI - k * (PI - 0.45);
            let top = body.torso(a0, neck - 0.012 * u, 0.012 * u);
            // over the shoulder: out and a little down
            let ridge_z = body.cap - 0.004 * u + 0.016 * u * (1.0 - k.abs()) - 0.022 * u * k.abs().powi(3);
            let back = body.torso_row(body.cap - 0.02 * u);
            let edge = vec3(k * reach, lerp(back[3] + back[2] + 0.018 * u, body.shoulder.y - 0.012 * u, k.abs().powf(2.4)), ridge_z);
            if v < 0.16 {
                let t = v / 0.16;
                let q = top.lerp(edge, t);
                return q + Vec3::Z * 0.012 * u * (t * PI).sin();
            }
            let t = (v - 0.16) / 0.84;
            let z = lerp(edge.z, hem, t);
            // hangs from the shoulder blades, wider and in folds further down
            let deepest = body.torso_row(z.clamp(body.split, body.cap));
            let free = deepest[3] + deepest[2] + 0.022 * u;
            let behind = lerp(edge.y, free.max(back[3] + back[2] + 0.018 * u) + 0.030 * u * t, smoothstep(0.0, 0.25, t));
            let fold = (k * 11.0 + noise(vec3(k * 2.0, 0.0, 0.5), seed)).sin() * 0.011 * u * smoothstep(0.05, 0.6, t);
            vec3(edge.x * lerp(1.0, 1.22, t), behind + fold - 0.030 * u * k.abs().powi(3) * (1.0 - t), z)
        };
        let n = 5;
        let columns = if self.p.faces.is_some() { 4 } else { 7 };
        let chains: Vec<Vec<u16>> = (0..columns)
            .map(|i| {
                let k = lerp(-0.95, 0.95, i as f32 / (columns - 1) as f32);
                let pts: Vec<Vec3> = (0..=n).map(|j| place(k, lerp(0.24, 1.0, j as f32 / n as f32))).collect();
                self.rig.chain(&format!("Cape{}_", i + 1), b::UPPER, &pts, Some(Swing { stiffness: 0.7, drag: 0.45, gravity: 0.30, radius: 0.012 * u, limit: 0.0 }))
            })
            .collect();
        let mut t = Shape::default();
        t.sheet(49, 30, false, mat, |x, v| vec2(x * 2.0, v), |x, v| {
            let k = x * 2.0 - 1.0;
            let p = place(k, 1.0 - v);
            let down = 1.0 - v;
            let root = if down < 0.16 { self.b.skin_at(p) } else { Skin::one(b::UPPER) };
            let root = if down < 0.16 { Skin::one(b::UPPER).mix(root, 0.35) } else { root };
            let c = ((k + 0.95) / 1.9).clamp(0.0, 1.0) * (columns - 1) as f32;
            let i = (c as usize).min(columns - 2);
            let t = ((down - 0.24) / 0.76).max(0.0);
            Vert::new(p, hang(root, &chains[i], t).mix(hang(root, &chains[i + 1], t), smoothstep(0.0, 1.0, c - i as f32)))
        });
        outward(&mut t, body.spine[2] - Vec3::Y * 0.05 * u);
        t.thicken(None, |_| 0.004 * u);
        s.add(&t);
        // a cord in front
        for m in [1.0f32, -1.0] {
            let at = place(m, 0.02);
            self.stud(s, at, self.away(at), 0.0085 * u, 0.005 * u, clasp, Skin::one(b::UPPER));
        }
        let l = place(1.0, 0.02);
        let mid = body.torso(0.0, neck - 0.022 * u, self.front_of(neck - 0.022 * u) + 0.006 * u);
        self.cord(s, &[l * vec3(-1.0, 1.0, 1.0), mid, l], Vec2::splat(0.0025 * u), |_| Vec3::NEG_Y, 14, clasp, |_| Skin::one(b::UPPER));
        let [w, _, bk, y, _] = body.torso_row(body.pit);
        for x in [0.5f32, -0.5] {
            self.rig.collider("UpperChest", vec3(x * w, y, body.pit), vec3(x * w, y, body.spine[1].z), bk, |s| s.starts_with("Cape"));
        }
        for (side, m) in [("Left", 1.0f32), ("Right", -1.0)] {
            let m = vec3(m, 1.0, 1.0);
            self.rig.collider(&format!("{side}UpperLeg"), body.hip * m, body.knee * m, body.leg_radius(0.4)[2] * 1.05, |s| s.starts_with("Cape"));
            self.rig.collider(&format!("{side}LowerLeg"), body.knee * m, body.ankle * m, body.leg_radius(1.3)[2] * 1.05, |s| s.starts_with("Cape"));
        }
    }

    /// Straps over both shoulders; `at(x)`: from the chest over the shoulder to the back.
    fn strap(&self, s: &mut Shape, side: f32, from: (f32, f32), to: (f32, f32), wide: f32, mat: u16) {
        let u = self.b.u;
        let body = self.b;
        let cap = body.cap;
        let over = |a: f32, z: f32| body.torso(a, z, self.worn(z)(a) + 0.005 * u);
        let x = body.torso_row(cap)[0] * 0.66;
        let top = vec3(side * x, 0.012 * u, 0.0);
        // height of the shoulder at that x
        let mut z = cap;
        while z < body.spine[4].z && body.torso_row(z)[0] > x {
            z += 0.002 * u;
        }
        let up = self.worn(z)(side * FRAC_PI_2) + 0.006 * u;
        let n = 5;
        let mut pts: Vec<Vec3> = (0..n).map(|i| { let t = i as f32 / n as f32; over(lerp(from.0, side * 0.62, t), lerp(from.1, cap - 0.012 * u, t)) }).collect();
        pts.push(top + Vec3::Z * (z + up));
        pts.extend((1..=n).map(|i| { let t = i as f32 / n as f32; over(lerp(side * (PI - 0.62), to.0, t), lerp(cap - 0.012 * u, to.1, t)) }));
        let mid = body.spine[3];
        self.cord(s, &pts, vec2(wide, 0.0022 * u), |p| p - vec3(p.x * 0.3, mid.y, p.z.min(cap - 0.03 * u)), 40, mat, |p| self.b.skin_at(p));
    }
    fn backpack(&self, s: &mut Shape, mat: u16, trim: u16, size: f32) {
        let u = self.b.u * size.sqrt();
        let body = self.b;
        let z = lerp(body.cap, body.spine[1].z, 0.52);
        let deep = 0.040 * u;
        let far = [0.25, 0.5, 0.75].iter().map(|t| { let z = lerp(body.cap, body.spine[1].z, *t); body.torso(PI, z, self.worn(z)(PI)).y }).fold(0.0, f32::max);
        let at = vec3(0.0, far + deep + 0.002 * u, z);
        let skin = Skin::one(b::UPPER).mix(Skin::one(b::CHEST), 0.4);
        self.case(s, at, vec3(0.066 * u, deep, 0.092 * u), Vec3::X, Vec3::Y, 0.5, mat, skin);
        // front pocket and flap
        self.case(s, at + vec3(0.0, deep * 0.92, -0.038 * u), vec3(0.046 * u, 0.017 * u, 0.036 * u), Vec3::X, Vec3::Y, 0.5, mat, skin);
        self.case(s, at + vec3(0.0, 0.004 * u, 0.062 * u), vec3(0.070 * u, deep * 1.05, 0.036 * u), Vec3::X, Vec3::Y, 0.55, trim, skin);
        for m in [1.0f32, -1.0] {
            self.strap(s, m, (m * 1.25, body.spine[2].z), (m * (PI - 0.45), lerp(body.pit, body.spine[2].z, 0.3)), 0.0095 * u, trim);
        }
    }
    /// A bag at the left hip on a strap across the chest.
    fn side_bag(&self, s: &mut Shape, mat: u16, trim: u16, size: f32) {
        let u = self.b.u;
        let body = self.b;
        let z = lerp(body.split, body.spine[0].z, 0.35);
        let a = 1.75f32;
        let half = vec3(0.066, 0.021, 0.048) * u * size;
        let base = body.torso(a, z, self.worn(z)(a) + half.y + 0.004 * u);
        let o = self.away(vec3(base.x, base.y, z));
        let skin = Skin::one(b::HIPS);
        let x = Vec3::Z.cross(o);
        self.case(s, base, half, x, o, 0.42, mat, skin);
        self.case(s, base + Vec3::Z * half.z * 0.45 + o * 0.003 * u, vec3(half.x * 1.03, half.y * 1.08, half.z * 0.58), x, o, 0.42, mat, skin);
        for k in [0.45f32, -0.45] {
            self.stud(s, base + x * half.x * k + o * (half.y + 0.004 * u) - Vec3::Z * half.z * 0.02, o, 0.0052 * u, 0.003 * u, trim, skin);
        }
        self.strap(s, -1.0, (1.45, z + half.z * 0.9), (2.15 - TAU, z + half.z * 0.9), 0.0085 * u, trim);
    }
    fn sword(&self, s: &mut Shape, back: bool, mat: u16, grip: u16, metal: u16, size: f32) {
        let u = self.b.u;
        let body = self.b;
        let long = 0.47 * u * size;
        // the mouth of the scabbard, the way the blade goes, the flat side
        let (at, way, flat, skin) = if back {
            let z = body.cap + 0.035 * u;
            let far = [0.1, 0.4, 0.7].iter().map(|t| { let z = lerp(body.cap, body.spine[1].z, *t); body.torso(PI, z, self.worn(z)(PI)).y }).fold(0.0, f32::max);
            (vec3(-0.075 * u, far + 0.018 * u, z), vec3(0.46, 0.04, -1.0).normalize(), Vec3::Y, Skin::one(b::UPPER))
        } else {
            let z = lerp(body.spine[0].z, body.spine[1].z, 0.30);
            let p = body.torso(1.15, z, self.worn(z)(1.15) + 0.014 * u);
            (p, vec3(0.16, 0.80, -0.46).normalize(), Vec3::X, Skin::one(b::HIPS))
        };
        let bend = way.cross(flat).normalize();
        let bend = if bend.z > 0.0 { bend } else { -bend };
        let pts = |a: f32, b: f32| -> Vec<Vec3> { (0..=6).map(|i| { let t = lerp(a, b, i as f32 / 6.0); at + way * t * long - bend * 0.030 * u * (t * (1.0 - t)) * 2.2 }).collect() };
        self.cord(s, &pts(0.0, 1.0), vec2(0.0115, 0.0068) * u, |_| flat, 18, mat, |_| skin);
        self.cord(s, &pts(-0.02, 0.03), vec2(0.0125, 0.0078) * u, |_| flat, 4, metal, |_| skin);
        self.cord(s, &pts(-0.34, -0.035), vec2(0.0095, 0.0068) * u, |_| flat, 10, grip, |_| skin);
        self.cord(s, &pts(-0.36, -0.335), vec2(0.0108, 0.0080) * u, |_| flat, 4, metal, |_| skin);
        let g = pts(-0.028, 0.0)[0];
        self.stud(s, g, -way, 0.0225 * u, 0.0030 * u, metal, skin);
        self.stud(s, g, way, 0.0225 * u, 0.0030 * u, metal, skin);
        if back {
            // the strap across the chest
            self.strap(s, -1.0, (1.35, body.spine[2].z), (2.2 - TAU, body.spine[2].z), 0.0075 * u, mat);
        }
    }
    fn gloves(&mut self, s: &mut Shape, mat: u16, size: f32) {
        let u = self.b.u;
        let from = lerp(1.90, 1.50, (size - 1.0).clamp(0.0, 1.0));
        let ring = ARM_RING;
        for side in 0..2 {
            let m = if side == 0 { Vec3::ONE } else { vec3(-1.0, 1.0, 1.0) };
            let first = s.faces.len();
            let rows = 6;
            let ids: Vec<Vec<u32>> = (0..rows)
                .map(|r| {
                    let t = lerp(from, 2.0, r as f32 / (rows - 1) as f32);
                    let sk = self.b.skin_arm(t);
                    let sk = if side == 1 { Skin(sk.0.map(|(b, w)| (other(b), w))) } else { sk };
                    (0..ring).map(|i| { let a = i as f32 / ring as f32 * TAU; s.vert(Vert::new(self.b.arm(a, t, lerp(0.0045, 0.0018, r as f32 / (rows - 1) as f32) * u) * m, sk)) }).collect()
                })
                .collect();
            s.net(&ids, true, mat, |x, v| vec2(x, v));
            if side == 1 {
                flip_from(s, first);
            }
            self.b.hand(s, ids.last().unwrap(), side == 1, mat, 0.0016 * u);
        }
        self.hide.hands = true;
    }
}
/// Join the last row of a sheet to its first and turn the faces outwards.
fn outward_tube(t: &mut Shape, cols: usize, rows: usize, mat: u16) {
    let ring = |r: usize| (0..cols).map(|c| (r * cols + c) as u32).collect::<Vec<u32>>();
    t.faces.clear();
    // the rows go once around, the last one would lie on the first
    let ids: Vec<Vec<u32>> = (0..rows - 1).chain([0]).map(ring).collect();
    t.net(&ids, true, mat, |x, v| vec2(x, v));
    let n = t.normals();
    let c: Vec<Vec3> = (0..cols).map(|c| (0..rows - 1).map(|r| t.verts[r * cols + c].p).sum::<Vec3>() / (rows - 1) as f32).collect();
    if (0..cols).map(|i| n[i].dot(t.verts[i].p - c[i])).sum::<f32>() < 0.0 {
        t.flip();
    }
    t.tidy();
}
