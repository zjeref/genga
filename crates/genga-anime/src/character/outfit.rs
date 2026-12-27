//! Clothes: surfaces that follow the body's formulas at a distance, with hems, collars and folds.

use super::{body::*, geo::*, head::HeadShape, looks::*, paint, rig::*, spec::*};
use genga_core::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Where the skin is out of sight.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hide {
    /// heights on the trunk
    pub trunk: [f32; 2],
    /// sleeves reach down to here (0 = bare arms)
    pub arms: f32,
    /// legs covered from the top to here, and from here down
    pub legs: f32,
    pub legs_low: f32,
    pub hands: bool,
}
/// All materials of one character.
#[derive(Default)]
pub struct Shelf {
    pub looks: Vec<(String, Finish)>,
    pub images: Vec<(String, Image)>,
}
impl Shelf {
    pub fn add(&mut self, name: &str, look: Finish) -> u16 {
        self.looks.push((name.into(), look));
        self.looks.len() as u16 - 1
    }
    pub fn image(&mut self, name: &str, i: Image) -> String {
        self.images.push((name.into(), i));
        name.into()
    }
}

pub struct Tailor<'a> {
    pub b: &'a Body,
    pub h: &'a HeadShape,
    pub p: &'a Person,
    pub shelf: &'a mut Shelf,
    pub rig: &'a mut Rig,
    pub hide: Hide,
    pub out: Vec<(String, Shape)>,
    /// surface of a skirt: waist, hem, flare, depth of the pleats, distance
    pub below: Option<[f32; 5]>,
    /// bones of that skirt, all around
    pub swing: Vec<Vec<u16>>,
    /// places of the vertices of the top
    pub top_at: Vec<(Part, f32, f32)>,
    /// the top is worn inside of the bottom, which begins at this height
    pub tuck: Option<f32>,
    /// how far trousers stand off the hips, metres
    pub under: f32,
    /// how far wide sleeves stand off, metres
    pub wide: f32,
    /// how thick and how loose the top is: a jacket goes over that
    pub inner: [f32; 2],
    /// half of the angle at which the next tail is open in front, 0 = closed
    pub slit: f32,
}

/// Distances of a garment by place.
struct Cut {
    /// from the skin
    base: f32,
    /// 0 tight .. 1 usual .. 2 baggy
    fit: f32,
    folds: f32,
    /// the trunk keeps at least this share of the width of the chest further down
    hang: f32,
    sleeve: f32,
    cuff: f32,
    leg: f32,
    seed: u32,
    /// sleeves that open towards the hand
    bell: f32,
    /// pressed edge down the front and back of trousers
    crease: f32,
}

/// Where the bones of a skirt hang, in degrees from the front: a narrow panel in the middle, three
/// on each thigh with one right on its crest, the rest wider.
const AROUND_SKIRT: [f32; 14] = [0.0, 9.0, 27.0, 52.0, 82.0, 112.0, 146.0, 180.0, 214.0, 248.0, 278.0, 308.0, 333.0, 351.0];
/// ... of a light figure
const AROUND_LIGHT: [f32; 10] = [0.0, 22.0, 52.0, 90.0, 138.0, 180.0, 222.0, 270.0, 308.0, 338.0];
/// So far opens what lies on the thigh of a light figure, in degrees. It goes with the thigh: with so few bones, cloth that
/// hangs from the hips slides off a lifted thigh to the side.
const ON_THIGH: f32 = 10.0;
fn around_skirt(chains: usize) -> &'static [f32] {
    if chains == AROUND_LIGHT.len() { &AROUND_LIGHT } else { &AROUND_SKIRT }
}
/// Where the bones of a skirt begin.
fn root_of(b: &Body, z0: f32, z1: f32) -> f32 {
    (b.hip.z + 0.004 * b.u).clamp(lerp(z0, z1, 0.6), lerp(z0, z1, 0.1))
}
/// Weights of a place on a skirt: `z` = waist, hem, height of the hips.
fn swing_skin(b: &Body, chains: &[Vec<u16>], [z0, z1, hip]: [f32; 3], a: f32, p: Vec3) -> Skin {
    let hips = Skin::one(b::HIPS);
    let n = chains.len();
    let d = a.to_degrees().rem_euclid(360.0);
    let around = around_skirt(n);
    let i = around.iter().rposition(|x| *x <= d).unwrap_or(0);
    let share = (d - around[i]) / (around.get(i + 1).unwrap_or(&360.0) - around[i]);
    let root = root_of(b, z0, z1);
    let t = ((root - p.z) / (root - z1)).max(0.0);
    let base = if p.z > hip { b.skin_trunk(p.z).mix(hips, smoothstep(z0, hip, p.z)) } else { hips };
    // in front the bend is short, right below the groin; behind it takes the whole seat
    let back = smoothstep(0.2, -0.6, a.cos());
    let u = b.u;
    let bend = smoothstep(b.hip.z + lerp(0.002, 0.050, back) * u, b.hip.z - lerp(0.050, 0.045, back) * u, p.z);
    if bend <= 0.0 {
        return base;
    }
    let own = |i: usize| { let c = &chains[i % n]; base.mix(Skin::along(c, t.min(0.999) * c.len() as f32, 0.42), bend) };
    own(i).mix(own(i + 1), smoothstep(0.0, 1.0, share))
}

impl<'a> Tailor<'a> {
    fn u(&self) -> f32 {
        self.b.u
    }
    pub(super) fn cloth(&mut self, name: &str, c: &str, c2: Option<&str>, print: Option<Print>) -> u16 {
        let main = hex(c);
        let second = hex(c2.unwrap_or("#f2f2f4"));
        let lum = paint::screen(main).dot(vec3(0.3, 0.6, 0.1));
        // light cloth has lighter shadows
        let shade = cool(lerp(0.62, 0.36, lum));
        let sign = |k| if name == "Top" { paint::sign(k, hex(c2.unwrap_or("#e0473f")), main, self.p.seed as u32) } else { None };
        let look = match print.and_then(|k| paint::cloth(k, main, second, self.p.seed as u32).or_else(|| sign(k))) {
            Some(i) => {
                let n = self.shelf.image(name, i);
                Finish { line_color: ink(main), ..Finish::picture(&n, [1.0; 3], shade) }
            }
            None => Finish::flat(main, shade),
        };
        self.shelf.add(name, look)
    }
    pub(super) fn trim(&mut self, name: &str, c: &str) -> u16 {
        self.cloth(name, c, None, None)
    }

    /// Outside distance for a garment.
    fn space(&self, c: &Cut) -> impl Fn(Part, f32, f32) -> f32 + use<'a> {
        let b = self.b;
        let u = b.u;
        let (base, fit, folds, hang, sleeve, cuff, leg, seed, bell_) = (c.base * u, c.fit, c.folds * u, c.hang, c.sleeve * u, c.cuff * u, c.leg * u, c.seed, c.bell * u);
        let fat = b.fat;
        let chest = b.torso_row(b.pit)[0].max(b.torso_row(lerp(b.pit, b.spine[2].z, 0.5))[0]);
        let deep = b.torso_row(b.pit)[1];
        let calf = b.leg_radius(1.3)[0];
        let skirt = self.below;
        let (tuck, under) = (self.tuck, self.under);
        let hip = lerp(b.split, b.spine[0].z, 0.45);
        let crease = c.crease;
        move |part, a, t| match part {
            Part::Trunk => {
                let [w, f, ..] = b.torso_row(t);
                let below = smoothstep(b.pit + 0.01 * u, b.spine[2].z, t);
                let side = a.sin().abs();
                let loose = lerp((deep * hang - f).max(0.0), (chest * hang - w).max(0.0), side) * below * fit.min(1.3);
                // folds: at the arm pit downwards, and where the cloth sits on the hips
                let q = vec3(a.sin() * 2.2, a.cos() * 2.2, t / u * 9.0);
                let fold = noise(q + vec3(0.0, 0.0, 0.7 * (a * 2.0).sin()), seed) * folds * below;
                // cloth is pulled out of the arm pits like rays, and gathers above the hips
                let from = vec2((w / u) * (FRAC_PI_2 - side.asin()), (t - b.pit) / u);
                let ray = (from.y.atan2(from.x + 0.004) * 7.0 + if a.cos() > 0.0 { 0.6 } else { 2.1 } + a.sin().signum()).sin();
                let rays = ray * smoothstep(0.004, 0.020, from.length()) * smoothstep(0.105, 0.030, from.length()) * smoothstep(0.012, -0.004, from.y);
                let gather = (t / u * 210.0 + (a * 2.0 + seed as f32).sin() * 2.2).sin() * bell((t - b.spine[1].z) / (0.028 * u)) * lerp(0.3, 1.0, side);
                let fold = fold + (1.3 * rays + 0.7 * gather) * folds;
                // cloth fills the corner below the arm pit: no hole to look through
                let corner = 0.0100 * u * side.powi(4) * bell((t - b.pit + 0.026 * u) / (0.030 * u));
                let own = base + loose + fit * 0.004 * u * below + fold + corner;
                if let Some(z) = tuck {
                    // inside of the waistband, puffed out above it
                    return own.min(lerp(0.0026 * u, own, smoothstep(z, z + 0.030 * u, t)));
                }
                // outside of trousers
                let own = if under > 0.0 { own.max((under + lerp(0.0034, 0.0060, bell((t - b.spine[1].z) / (0.03 * u))) * u) * smoothstep(b.spine[1].z + 0.07 * u, b.spine[1].z + 0.02 * u, t)) } else { own };
                match skirt {
                    // hangs over the skirt, not through it
                    Some([z0, z1, flare, deep, out]) if base > out * 0.99 && t < z0 + 0.045 * u => {
                        let down = ((z0 - t) / (z0 - z1)).clamp(0.0, 1.0);
                        let row = b.torso_row(hip);
                        let gone = if t < hip { lerp(row[1] - f, row[0] - w, side).max(0.0) } else { 0.0 };
                        own.max(out + flare * down.powf(1.7) + deep * (0.10 + 0.90 * down.powf(0.8)) + gone + base * 0.45 + 0.0045 * u * bell((t - z0) / (0.022 * u))) + fold.abs() * 0.3
                    }
                    _ => own,
                }
            }
            Part::Arm => {
                let q = vec3(a.sin() * 1.3, a.cos() * 1.3, t * 5.0);
                let bend = bell((t - 1.0) / 0.34);
                let ring = ((t * 26.0 + (a + 0.7).sin() * 1.1).sin() * 0.5) * bend + ((t * 21.0 + (a * 1.0 + 1.9).cos() * 1.3).sin() * 0.35) * smoothstep(1.45, 1.75, t);
                let grow = smoothstep(0.05, 0.55, t);
                // sleeves keep their width while the arm gets thinner
                let r = b.arm_radius(t)[0];
                let full = b.arm_radius(0.55)[0];
                base * lerp(0.80, 0.42, grow) + (sleeve * 0.55 * fat * fit + (full - r).max(0.0) * 0.55 * fit.min(1.4)) * grow + bell_ * smoothstep(0.25, 1.9, t) - cuff * smoothstep(1.78, 1.96, t) + (ring * if bell_ > 0.0 { 0.3 } else { 1.0 } + 0.7 * noise(q, seed + 1)) * folds * 0.9 * grow
            }
            Part::Leg => {
                let r = b.leg_radius(t)[0];
                let grow = smoothstep(0.15, 0.7, t);
                let bend = bell((t - 1.05) / 0.22);
                let ring = ((t * 24.0 + (a + 0.4).sin() * 1.2).sin() * 0.5) * bend + ((t * 22.0 + (a + 2.0).cos() * 1.2).sin() * 0.6) * smoothstep(1.62, 1.9, t);
                let q = vec3(a.sin() * 1.4, a.cos() * 1.4, t * 3.5);
                let ridge = crease * u * bell(a.sin() / 0.16) * smoothstep(0.25, 0.6, t);
                ridge + base + leg * fat * grow * fit + (calf - r).max(0.0) * 0.62 * smoothstep(1.25, 1.6, t) * fit.min(1.4) + (ring + 0.8 * noise(q, seed + 2)) * folds * grow
            }
            _ => base,
        }
    }

    /// Turn an edge inwards so that cloth has thickness. `flip`: rows run against the direction of growth.
    pub(super) fn hem(&self, s: &mut Shape, ring: &[u32], closed: bool, axis: Vec3, thick: f32, deep: f32, mat: u16, flip: bool) {
        let n = ring.len();
        let mid = ring.iter().map(|i| s.verts[*i as usize].p).sum::<Vec3>() / n as f32;
        // the way back along the cloth, from the faces next to the edge
        let mut back = vec![Vec3::ZERO; n];
        let place: std::collections::HashMap<u32, usize> = ring.iter().enumerate().map(|(i, v)| (*v, i)).collect();
        for f in &s.faces {
            for k in 0..4 {
                let (a, b) = (f.v[k], f.v[(k + 1) % 4]);
                for (a, b) in [(a, b), (b, a)] {
                    if let (Some(i), false) = (place.get(&a), place.contains_key(&b)) {
                        back[*i] = (s.verts[b as usize].p - s.verts[a as usize].p).normalize_or_zero();
                    }
                }
            }
        }
        let mut rows = vec![ring.to_vec()];
        for (inside, up) in [(thick, 0.0), (thick * 1.1, deep)] {
            rows.push(
                ring.iter()
                    .enumerate()
                    .map(|(k, i)| {
                        let v = s.verts[*i as usize];
                        let q = mid - v.p;
                        let q = (q - axis * q.dot(axis)).normalize_or_zero();
                        let along = if back[k] == Vec3::ZERO { -axis } else { back[k] };
                        s.vert(Vert { p: v.p + q * inside + along * up, n: Vec3::ZERO, ..v })
                    })
                    .collect(),
            );
        }
        let first = s.faces.len();
        s.net(&rows, closed, mat, |u, v| vec2(u, v * 0.02));
        if flip {
            flip_from(s, first);
        }
    }
    /// A band of cloth on an edge: cuff, waistband, ribbing. Returns its outer ring.
    #[allow(clippy::too_many_arguments)]
    fn band(&self, s: &mut Shape, ring: &[u32], axis: Vec3, long: f32, out: f32, shrink: f32, mat: u16, flip: bool) -> Vec<u32> {
        let n = ring.len();
        let mid = ring.iter().map(|i| s.verts[*i as usize].p).sum::<Vec3>() / n as f32;
        let mut rows: Vec<Vec<u32>> = vec![];
        // starts a little under the cloth it hangs on
        for (t, o) in [(-0.10, -0.6), (0.0, 0.2), (0.12, 1.0), (0.5, 1.0), (0.88, 1.0), (1.0, 0.4)] {
            rows.push(
                ring.iter()
                    .map(|i| {
                        let v = s.verts[*i as usize];
                        let q = v.p - mid;
                        let q = q - axis * q.dot(axis);
                        let r = q.normalize_or_zero();
                        s.vert(Vert { p: v.p + axis * long * t + r * out * o - q * shrink * smoothstep(-0.1, 0.4, t), ..v })
                    })
                    .collect(),
            );
        }
        let first = s.faces.len();
        s.net(&rows, true, mat, |u, v| vec2(u, v * 0.1));
        if flip {
            flip_from(s, first);
        }
        let end = rows.pop().unwrap();
        self.hem(s, &end, true, axis, 0.0025 * self.u(), (0.012 * self.u()).min(long.abs() * 0.8), mat, flip);
        end
    }

    fn arm_axis(&self, side: usize) -> Vec3 {
        let d = (self.b.wrist - self.b.elbow).normalize();
        if side == 0 { d } else { d * vec3(-1.0, 1.0, 1.0) }
    }

    /// Point on the trunk at an angle and height, `out` metres away.
    fn on(&self, a: f32, z: f32, out: f32) -> Vec3 {
        self.b.torso(a, z, out)
    }
    /// A strip or patch lying on the trunk. `at(u, v)`: angle, height, distance.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn patch(&self, s: &mut Shape, cols: usize, rows: usize, thick: f32, mat: u16, inner: Option<u16>, at: impl Fn(f32, f32) -> (f32, f32, f32)) {
        let mut t = Shape::default();
        t.sheet(cols, rows, false, mat, |u, v| vec2(u, v), |u, v| {
            let (a, z, o) = at(u, v);
            let p = self.on(a, z, o);
            Vert::new(p, self.b.skin_at(p))
        });
        // seen from outside
        let n = t.normals();
        let k = t.verts.len() / 2;
        let p = t.verts[k].p;
        if n[k].dot(vec3(p.x, p.y - 0.01, 0.0)) < 0.0 {
            t.flip();
        }
        t.thicken(inner, |_| thick);
        s.add(&t);
    }
    /// Small round things: buttons, pins.
    fn button(&self, s: &mut Shape, at: Vec3, out: Vec3, r: f32, mat: u16) {
        let skin = self.b.skin_at(at);
        self.stud(s, at, out, r, r * 0.35, mat, skin);
    }
    pub(super) fn stud(&self, s: &mut Shape, at: Vec3, out: Vec3, r: f32, high: f32, mat: u16, skin: Skin) {
        let z = out.normalize();
        let x = z.any_orthonormal_vector();
        let y = z.cross(x);
        let ids = s.sheet(12, 4, true, mat, |u, v| vec2(u, v), |u, v| {
            let a = u * TAU;
            let (rr, h) = [(1.0, -0.4), (1.0, 0.7), (0.82, 1.0), (0.4, 0.92)][(v * 3.0).round() as usize];
            Vert::new(at + (x * a.cos() + y * a.sin()) * r * rr + z * high * h, skin).line(0.6)
        });
        s.cap(ids.last().unwrap(), true, mat, vec2(0.5, 0.5), Vec3::ZERO);
    }
    /// Direction away from the trunk.
    pub(super) fn away(&self, p: Vec3) -> Vec3 {
        let [w, f, b, y, _] = self.b.torso_row(p.z);
        let d = if p.y < y { f } else { b };
        vec3(p.x / (w * w), (p.y - y) / (d * d), 0.0).normalize_or(Vec3::NEG_Y)
    }

    // ------------------------------------------------------------ collars

    /// A shirt collar that stands up and folds over, with points at the front.
    fn shirt_collar(&self, s: &mut Shape, z: f32, out: f32, gap: f32, mat: u16, size: f32) {
        let u = self.u() * lerp(1.0, self.b.fat, 0.3);
        let n = 41;
        let rows: [(f32, f32); 6] = [(-0.006, 0.0), (0.0045, 0.0004), (0.0110, 0.0012), (0.0108, 0.0032), (0.0040, 0.0052), (-0.0045, 0.0066)];
        let mut t = Shape::default();
        t.sheet(n, rows.len(), false, mat, |u, v| vec2(u, v), |x, v| {
            let a = lerp(gap, TAU - gap, x);
            let front = bell(a.min(TAU - a) / 0.50);
            let (h, o) = rows[(v * (rows.len() - 1) as f32).round() as usize];
            let turned = smoothstep(0.5, 1.0, v);
            // the points reach down in front; the collar is lower in front than behind
            let h = h * size - front * turned * 0.0125 * size - 0.005 * bell(a.min(TAU - a) / 0.9);
            // above the edge it follows the neck, below it lies on the shoulders
            let q = self.on(a, z + h.min(0.0) * u, out + o * u * size + front * turned * 0.003 * u);
            let p = vec3(q.x, q.y, z + h * u);
            Vert::new(p, Skin::one(b::NECK).mix(Skin::one(b::UPPER), 0.75))
        });
        t.thicken(None, |_| 0.0014 * u);
        s.add(&t);
    }
    /// Ribbed ring at the neck.
    fn neck_band(&self, s: &mut Shape, ring: &[u32], high: f32, mat: u16) {
        self.band(s, ring, vec3(0.0, -0.12, 1.0).normalize(), high * self.u(), 0.0012 * self.u(), 0.10, mat, false);
    }
    /// Lapels: broad edges that lie on the chest. `edge(z)`: angle of the opening.
    fn lapels(&self, s: &mut Shape, low: f32, high: f32, out: f32, edge: &dyn Fn(f32) -> f32, wide: f32, mat: u16) {
        let u = self.u();
        for side in [1.0f32, -1.0] {
            self.patch(s, 7, 22, 0.0022 * u, mat, None, |x, v| {
                // from the button up to the shoulder and around the neck
                let z = lerp(low, high, v);
                let e = edge(z);
                let notch = bell((v - 0.70) / 0.035) * 0.45;
                let w = wide * (0.10 + 0.90 * smoothstep(0.0, 0.62, v)) * (1.0 - 0.45 * smoothstep(0.74, 1.0, v)) * (1.0 - notch * x);
                let a = e - 0.02 + w * x;
                (a * side, z - 0.006 * u * x * v, out + (0.0035 + 0.004 * (1.0 - (2.0 * x - 1.0).powi(2))) * u)
            });
        }
    }
    /// How far the clothes so far stand out in front of the skin at a height.
    pub(super) fn front_of(&self, z: f32) -> f32 {
        let u = self.u();
        let y = self.out.iter().filter(|o| o.0 == "Top").flat_map(|o| &o.1.verts).filter(|v| v.p.x.abs() < 0.012 * u && (v.p.z - z).abs() < 0.010 * u).fold(f32::MAX, |y, v| y.min(v.p.y));
        if y == f32::MAX { 0.004 * u } else { (self.on(0.0, z, 0.0).y - y).clamp(0.0, 0.05 * u) }
    }
    /// A tie, from the collar down.
    fn necktie(&self, s: &mut Shape, z: f32, mat: u16) {
        let u = self.u();
        // under a jacket it ends where that closes
        let jacket = self.p.over.kind != Over::None;
        let end = if jacket { lerp(self.b.pit, self.waist(), 0.52) } else { lerp(self.b.spine[1].z, z, 0.12) };
        let lift = if jacket { 0.0016 } else { 0.0030 } * u;
        let rows: Vec<f32> = (0..20).map(|i| self.front_of(lerp(end, z - 0.012 * u, i as f32 / 19.0))).collect();
        // hangs straight over small hollows
        let out: Vec<f32> = (0..20usize).map(|i| rows[i.saturating_sub(2)..(i + 3).min(20)].iter().copied().fold(0.0, f32::max)).collect();
        self.patch(s, 5, 20, lift, mat, None, |x, v| {
            let q = lerp(end, z - 0.012 * u, v);
            let w = if jacket { lerp(0.0100, 0.0062, v) } else { lerp(0.0165, 0.0062, v.powf(0.8)) };
            let half = self.b.torso_row(q)[0];
            ((x * 2.0 - 1.0) * w * u / half, q - (1.0 - (2.0 * x - 1.0).abs()) * 0.012 * u * smoothstep(0.08, 0.0, v), out[(v * 19.0).round() as usize] + lift)
        });
        let p = self.on(0.0, z - 0.006 * u, self.front_of(z - 0.008 * u) + 0.003 * u);
        let mut t = Shape::default();
        t.sheet(8, 5, true, mat, |u, v| vec2(u, v), |a, v| {
            let r = lerp(0.0062, 0.0092, v) * u;
            let k = a * TAU;
            Vert::new(p + vec3(k.sin() * r, -k.cos() * r * 0.62, (v - 0.5) * 0.017 * u), self.b.skin_at(p))
        });
        let top: Vec<u32> = (32..40).collect();
        t.cap(&top, true, mat, vec2(0.5, 1.0), Vec3::ZERO);
        s.add(&t);
    }
    /// A bow with two loops and two ends.
    pub(super) fn bow(&self, s: &mut Shape, at: Vec3, front: Vec3, size: f32, tails: f32, mat: u16, skin: Skin) {
        let z = front.normalize();
        let x = Vec3::Z.cross(z).normalize_or(Vec3::X);
        let y = z.cross(x);
        for side in [1.0f32, -1.0] {
            // loop
            let mut t = Shape::default();
            t.sheet(7, 9, false, mat, |u, v| vec2(u, v), |a, v| {
                let k = a * 2.0 - 1.0;
                let w = lerp(0.16, 0.52, smoothstep(0.0, 0.85, v)) * (1.0 - 0.10 * smoothstep(0.8, 1.0, v));
                let puff = (PI * v).sin() * 0.24 * (1.0 - k * k * 0.75);
                Vert::new(at + (x * side * (v * 1.05 + 0.04) + y * (k * w + 0.10 * v) + z * (puff + 0.06)) * size, skin)
            });
            t.thicken(None, |v| 0.10 * size * if v.p == at { 0.0 } else { 1.0 });
            if side > 0.0 {
                t.flip();
            }
            s.add(&t);
            if tails > 0.0 {
                let mut t = Shape::default();
                t.sheet(5, 9, false, mat, |u, v| vec2(u, v), |a, v| {
                    let k = a * 2.0 - 1.0;
                    let w = lerp(0.13, 0.27, v);
                    let cut = 0.16 * (1.0 - k.abs()) * smoothstep(0.7, 1.0, v);
                    Vert::new(at + (x * (side * (0.10 + 0.42 * v) + k * w) - y * (v * tails - cut) + z * (0.05 + 0.04 * (v * 7.0).sin())) * size, skin)
                });
                t.thicken(None, |_| 0.05 * size);
                if t.normals()[7].dot(z) < 0.0 {
                    t.flip();
                }
                s.add(&t);
            }
        }
        let mut t = Shape::default();
        t.sheet(10, 6, true, mat, |u, v| vec2(u, v), |a, v| {
            let (a, k) = (a * TAU, (v - 0.5) * PI);
            Vert::new(at + (x * a.cos() * k.cos() * 0.17 + z * (0.10 + a.sin() * k.cos() * 0.15) + y * k.sin() * 0.20) * size, skin)
        });
        let n = t.normals();
        if n[12].dot(t.verts[12].p - at - z * 0.1 * size) < 0.0 {
            t.flip();
        }
        s.add(&t);
    }

    // ------------------------------------------------------------ pieces

    /// Heights of the usual hems.
    pub(super) fn waist(&self) -> f32 {
        lerp(self.b.spine[1].z, self.b.spine[0].z, 0.12)
    }
    pub(super) fn hip(&self) -> f32 {
        lerp(self.b.split, self.b.spine[0].z, 0.38)
    }

    /// Something for the upper body. `low`: hem; returns the ends.
    #[allow(clippy::too_many_arguments)]
    fn shirt(&self, s: &mut Shape, mat: u16, cut: &Cut, low: f32, top: f32, sleeves: f32, open: Option<&dyn Fn(f32) -> f32>) -> Ends {
        let space = self.space(cut);
        let first = s.verts.len();
        let e = self.b.cover(s, &Fit { mat, bottom: low, top, sleeves: sleeves * 2.0, legs: None, out: &space, rows: [((self.b.pit - low) / (0.0125 * self.u())).ceil().max(4.0) as usize, (sleeves * 22.0) as usize + 4, 4], open });
        let u = self.u();
        // what hangs over a skirt goes with it
        if let Some([z0, z1, ..]) = self.below.filter(|_| !self.swing.is_empty()) {
            let hip = lerp(self.b.split, self.b.spine[0].z, 0.45);
            for (i, (part, a, z)) in e.at.iter().enumerate() {
                if *part == Part::Trunk && *z < z0 {
                    let v = &mut s.verts[first + i];
                    v.skin = swing_skin(self.b, &self.swing, [z0, z1, hip], a.rem_euclid(TAU), v.p);
                }
            }
        }
        self.hem(s, &e.bottom, open.is_none(), Vec3::NEG_Z, 0.003 * u, 0.02 * u, mat, true);
        self.hem(s, &e.top, open.is_none(), Vec3::Z, 0.002 * u, 0.006 * u, mat, false);
        e
    }
    /// Wide enough for what is worn below.
    fn around(&self, c: Cut) -> Cut {
        Cut { base: c.base.max(self.inner[0] + 0.0030), fit: c.fit.max(self.inner[1]), ..c }
    }
    fn arms_end(&self, s: &mut Shape, e: &Ends, mat: u16) {
        for side in 0..2 {
            self.hem(s, &e.arms[side], true, self.arm_axis(side), 0.003 * self.u(), 0.03 * self.u(), mat, side == 1);
        }
    }
    fn cuffs(&self, s: &mut Shape, e: &Ends, long: f32, out: f32, shrink: f32, mat: u16) {
        for side in 0..2 {
            self.band(s, &e.arms[side], self.arm_axis(side), long * self.u(), out * self.u(), shrink, mat, side == 1);
        }
    }

    /// A tube of cloth from the waist down that swings. `flare`: metres wider at the hem.
    #[allow(clippy::too_many_arguments)]
    pub fn skirt(&mut self, s: &mut Shape, mat: u16, z0: f32, z1: f32, flare: f32, pleats: usize, deep: f32, out: f32, name: &str) {
        let u = self.u();
        let b = self.b;
        if name == "Skirt" {
            self.below = Some([z0, z1, flare, deep, out]);
        }
        let cols = if pleats > 0 { pleats * 4 } else { 72 };
        let rows = (((z0 - z1) / (0.018 * u)).ceil() as usize).clamp(6, 40);
        let hip = lerp(b.split, b.spine[0].z, 0.45);
        // widest place of the hips so far: cloth does not follow the body back in
        let long = z0 - z1;
        let point = |a: f32, z: f32| -> Vec3 {
            let below = ((z0 - z) / long).clamp(0.0, 1.0);
            let p = if z > hip { b.torso(a, z, out) } else {
                let q = b.torso(a, hip, out);
                vec3(q.x, q.y, z)
            };
            let c = vec3(0.0, 0.010 * u, 0.0);
            let r = vec3(p.x - c.x, p.y - c.y, 0.0);
            // round out to the hem
            let round = r.normalize_or(Vec3::Y);
            p + round * flare * below.powf(1.7)
        };
        // bones that swing: all around, from the hips to the hem
        let light = self.p.faces.is_some();
        let n = match (light, long > 0.42 * u) { (true, true) => 3, (true, false) => 2, (_, true) => 5, _ => 3 };
        // front and sides go with the thigh; the back goes with both, so that it comes along when
        // somebody sits down and stays when only one leg moves
        // the flare of the front has to go when it lies on the thigh: it follows by less
        let front = [self.rig.helper("LeftSkirtFront", "LeftUpperLeg", 0.80), self.rig.helper("RightSkirtFront", "RightUpperLeg", 0.80)];
        // the middle drops between the legs and closes the view when somebody sits
        let new = !self.rig.names.iter().any(|n| n == "SkirtMiddle");
        let middle = self.rig.helper("SkirtMiddle", "LeftUpperLeg", 0.43);
        if new {
            self.rig.towards("SkirtMiddle", "RightUpperLeg", 0.30);
        }
        let mut back = [[0u16; 2]; 2];
        for (i, (own, other)) in [("Left", "Right"), ("Right", "Left")].iter().enumerate() {
            for (k, (name, share)) in [("SkirtSide", 0.25), ("SkirtBack", 0.5)].iter().enumerate() {
                let new = !self.rig.names.contains(&format!("{own}{name}"));
                back[i][k] = self.rig.helper(&format!("{own}{name}"), &format!("{own}UpperLeg"), 1.0);
                if new {
                    self.rig.towards(&format!("{own}{name}"), &format!("{other}UpperLeg"), *share);
                }
            }
        }
        let around = around_skirt(if light { AROUND_LIGHT.len() } else { 0 });
        let chains: Vec<Vec<u16>> = (0..around.len())
            .map(|i| {
                let a = around[i].to_radians();
                let from = root_of(b, z0, z1);
                let pts: Vec<Vec3> = (0..=n).map(|k| point(a, lerp(from, z1, k as f32 / n as f32))).collect();
                let side = (i > around.len() / 2) as usize;
                let parent = match a.min(TAU - a) { q if q < 0.1 => middle, q if q < 0.95 => front[side], q if q < 2.0 => b::THIGH + side as u16, q if q < 2.5 => back[side][0], _ => back[side][1] };
                // stiff enough to stay on the thighs of somebody who sits, and under them
                let (stiffness, gravity) = match a.min(TAU - a) { q if light && (0.1..0.95).contains(&q) => (2.4, 0.6), q if q < 0.95 => (2.4, 0.12), q if q < 2.0 => (1.8, 0.22), _ => (2.8, 0.03) };
                self.rig.chain(&format!("{name}{}_", i + 1), parent, &pts, Some(Swing { stiffness, drag: 0.5, gravity, radius: 0.007 * u, limit: if light && (0.1..2.0).contains(&a.min(TAU - a)) { ON_THIGH } else { 35.0 } }))
            })
            .collect();
        let seed = self.p.seed as u32;
        let slit = self.slit;
        let near = ((slit / TAU * cols as f32).round() as usize).max(1);
        let ids: Vec<Vec<u32>> = (0..rows)
            .map(|r| {
                let v = r as f32 / (rows - 1) as f32; // from the hem up
                (0..cols)
                    .map(|c| {
                        // the columns next to a slit stand exactly at its edges
                        let a = if slit > 0.0 && c == near { slit } else if slit > 0.0 && c + near == cols { TAU - slit } else { c as f32 / cols as f32 * TAU };
                        let z = lerp(z1, z0, v);
                        let mut p = point(a, z);
                        let below = 1.0 - v;
                        if pleats > 0 {
                            // knife pleats: a slow rise and a quick drop
                            let k = [0.0, 1.0, 0.92, -0.35][c % 4];
                            let o = vec3(p.x, p.y, 0.0).normalize_or(Vec3::Y);
                            p += o * k * deep * (0.10 + 0.90 * below.powf(0.8));
                        } else {
                            let o = vec3(p.x, p.y, 0.0).normalize_or(Vec3::Y);
                            let wave = (a * 9.0 + noise(vec3(a.sin(), a.cos(), 0.0) * 1.4, seed) * 2.6).sin();
                            p += o * wave * deep * below.powf(1.2);
                        }
                        s.vert(Vert::new(p, swing_skin(b, &chains, [z0, z1, hip], a, p)))
                    })
                    .collect()
            })
            .collect();
        s.net(&ids, true, mat, |x, v| vec2(x * 2.0, v));
        self.hem(s, &ids[0], true, Vec3::NEG_Z, 0.0025 * u, 0.03 * u, mat, true);
        self.hem(s, ids.last().unwrap(), true, Vec3::Z, 0.002 * u, 0.01 * u, mat, false);
        // legs push the cloth
        let (h, k, a) = (b.hip, b.knee, b.ankle);
        let m = vec3(-1.0, 1.0, 1.0);
        for (side, m) in [("Left", Vec3::ONE), ("Right", m)] {
            // the thigh gets thinner towards the knee: two capsules
            for (from, to, at) in [(0.0, 0.5, 0.12), (0.5, 1.0, 0.70)] {
                let r = b.leg_radius(at)[1] + 0.006 * u;
                self.rig.collider(&format!("{side}UpperLeg"), h.lerp(k, from) * m, h.lerp(k, to) * m, r, |s| s.starts_with(name));
            }
            if long > 0.42 * u {
                self.rig.collider(&format!("{side}LowerLeg"), k * m, a * m, b.leg_radius(1.3)[2] + 0.004 * u, |s| s.starts_with(name));
            }
        }
        self.rig.arm.springs.iter_mut().filter(|s| s.name.starts_with(name)).for_each(|s| s.hang = s.limit > ON_THIGH);
        if name == "Skirt" {
            self.swing = chains;
        }
    }

    fn belt(&self, s: &mut Shape, z: f32, high: f32, out: f32, mat: u16) -> Vec<Vec<u32>> {
        let u = self.u();
        let ids = s.sheet(56, 6, true, mat, |x, v| vec2(x, v * 0.1), |x, v| {
            let a = x * TAU;
            let (t, o) = [(0.0, -0.5), (0.0, 0.6), (0.2, 1.0), (0.8, 1.0), (1.0, 0.6), (1.0, -0.5)][(v * 5.0).round() as usize];
            let p = self.on(a, z + (t - 0.5) * high * u, out + o * 0.0022 * u);
            Vert::new(p, self.b.skin_at(p))
        });
        ids
    }

    pub fn bottom(&mut self) {
        let u = self.u();
        let p = self.p.bottom.clone();
        let c = p.color.clone().unwrap_or("#3b4256".into());
        let fit = p.fit.unwrap_or(1.0);
        let long = p.length.unwrap_or(1.0);
        let mut s = Shape::default();
        let mat = self.cloth("Bottom", &c, p.color2.as_deref(), p.print);
        let waist = self.waist() + 0.006 * u;
        let seed = self.p.seed as u32 + 40;
        // a top that hangs over it hides the belt
        let bare = !self.hangs();
        use Bottom::*;
        match p.kind {
            None => {}
            Trousers | Jeans | Shorts | WideTrousers | Leggings | SweatPants | Churidar => {
                let (end, base, leg, folds, fit) = match p.kind {
                    Shorts => (0.62 * long, 0.004, 0.012, 0.0010, fit),
                    Leggings | Churidar => (1.95 * long.min(1.0), 0.0020, 0.0, 0.0004, 0.0),
                    SweatPants => (1.86 * long.min(1.04), 0.0045, 0.0085, 0.0016, fit * 1.1),
                    WideTrousers => (1.96 * long.min(1.0), 0.0045, 0.0200, 0.0020, fit * 1.2),
                    Jeans => (1.97 * long.min(1.01), 0.0030, 0.0008, 0.0015, fit * 0.70),
                    _ => (1.985 * long.min(1.005), 0.0032, 0.0012, 0.0014, fit * 0.85),
                };
                let cut = Cut { base, fit, folds, hang: 0.0, sleeve: 0.0, cuff: 0.0, leg, seed, bell: 0.0, crease: if p.kind == Trousers { 0.0045 } else { 0.0 } };
                let space = self.space(&cut);
                let shin = p.kind == SweatPants;
                let e = self.b.cover(&mut s, &Fit { mat, bottom: 0.0, top: waist, sleeves: 0.0, legs: Some(end), out: &space, rows: [12, 4, (end * 17.0) as usize + 5], open: Option::None });
                for side in 0..2 {
                    if shin {
                        self.band(&mut s, &e.legs[side], Vec3::NEG_Z, 0.020 * u, 0.0008 * u, 0.22, mat, side == 0);
                    } else {
                        self.hem(&mut s, &e.legs[side], true, Vec3::NEG_Z, 0.003 * u, 0.03 * u, mat, side == 0);
                    }
                }
                self.belt(&mut s, waist - 0.006 * u, 0.017, if bare { 0.0050 } else { 0.0030 } * u, mat);
                self.under = if bare { 0.0095 * u } else { (base + folds) * u + 0.0004 * u }.max(0.0054 * u);
                if bare && matches!(p.kind, Trousers | Jeans | WideTrousers) {
                    let m = self.trim("Belt", p.color2.as_deref().filter(|_| p.print.is_none()).unwrap_or("#3a2a22"));
                    self.belt(&mut s, waist - 0.006 * u, 0.012, 0.0072 * u, m);
                    let g = self.trim("Buckle", "#c9b26a");
                    self.patch(&mut s, 4, 4, 0.002 * u, g, Option::None, |x, v| ((x - 0.5) * 0.24, waist - 0.006 * u + (v - 0.5) * 0.015 * u, 0.0100 * u));
                }
                self.hide.trunk[0] = 0.0;
                self.hide.trunk[1] = self.hide.trunk[1].max(waist - 0.012 * u);
                self.hide.legs = end - 0.05;
            }
            Skirt | PleatedSkirt | LongSkirt | StraightSkirt | Hakama => {
                let full = waist - self.b.ankle.z;
                let (len, flare, pleats, deep) = match p.kind {
                    Skirt => (0.54 * full * long, 0.050 * u, 0, 0.0040 * u),
                    PleatedSkirt => (0.515 * full * long, 0.044 * u, 22, 0.0075 * u),
                    LongSkirt => (0.80 * full * long * if self.p.top.kind == Top::Sari { 1.18 } else { 1.0 }, 0.085 * u, 0, 0.0080 * u),
                    StraightSkirt => (0.93 * full * long, 0.014 * u, 0, 0.0022 * u),
                    _ => (0.95 * full * long.min(1.0), 0.060 * u, 14, 0.0085 * u),
                };
                // nothing shows under a skirt that opens but plain dark shorts
                {
                    let c = paint::screen(hex(&c)) * 0.40;
                    let dark = self.trim("Under", &format!("#{:02x}{:02x}{:02x}", (c.x * 255.0) as u8, (c.y * 255.0) as u8, (c.z * 255.0) as u8));
                    let cut = Cut { base: 0.0025, fit: 0.0, folds: 0.0, hang: 0.0, sleeve: 0.0, cuff: 0.0, leg: 0.0, seed, bell: 0.0, crease: 0.0 };
                    let space = self.space(&cut);
                    // well over half of the thigh, above the hem of a short skirt
                    let end = ((self.b.hip.z - waist + len) / (self.b.hip.z - self.b.knee.z) - 0.16).clamp(0.30, 0.72);
                    // kept in at the groin, where a lifted thigh would push it through the skirt
                    let space = |p: Part, a: f32, t: f32| match p {
                        Part::Leg => lerp(-0.016 * u, space(p, a, t), smoothstep(0.08, end - 0.08, t)),
                        _ => -0.016 * u,
                    };
                    let e = self.b.cover(&mut s, &Fit { mat: dark, bottom: 0.0, top: self.b.hip.z - 0.018 * u, sleeves: 0.0, legs: Some(end), out: &space, rows: [4, 4, 9], open: Option::None });
                    for side in 0..2 {
                        self.hem(&mut s, &e.legs[side], true, Vec3::NEG_Z, 0.002 * u, 0.02 * u, dark, side == 0);
                    }
                    self.hide.legs = self.hide.legs.max(end - 0.06);
                }
                self.skirt(&mut s, mat, waist, waist - len, flare * lerp(0.7, 1.3, fit * 0.5), pleats, deep, 0.0055 * u, "Skirt");
                if bare {
                    self.belt(&mut s, waist - 0.002 * u, 0.016, 0.0075 * u, mat);
                }
                self.hide.trunk[0] = 0.0;
                self.hide.trunk[1] = self.hide.trunk[1].max(waist - 0.012 * u);
            }
        }
        self.out.push(("Bottom".into(), s));
    }

    /// Does the lower edge of the top hang over the bottom?
    fn hangs(&self) -> bool {
        !self.tucked() || matches!(self.p.top.kind, Top::Hoodie | Top::Sailor | Top::Gakuran)
    }
    /// Is the top worn inside of trousers or a skirt?
    fn tucked(&self) -> bool {
        let (t, b) = (&self.p.top, self.p.bottom.kind);
        let skirt = !matches!(b, Bottom::Jeans | Bottom::Shorts | Bottom::SweatPants | Bottom::Leggings | Bottom::Churidar | Bottom::Trousers);
        // with a skirt a kurta is a short one, worn inside
        t.length.is_none() && (skirt || matches!(t.kind, Top::Shirt | Top::Blouse) && b == Bottom::Trousers)
    }
    pub fn top(&mut self) {
        let u = self.u();
        let p = self.p.top.clone();
        let c = p.color.clone().unwrap_or(usual_color(p.kind).into());
        let c2 = p.color2.clone();
        let fit = p.fit.unwrap_or(1.0);
        let long = p.length.unwrap_or(1.0);
        let mut s = Shape::default();
        let sari = p.kind == Top::Sari;
        let mat = if sari { self.cloth("Top", c2.as_deref().unwrap_or("#e3b64a"), Option::None, Option::None) } else { self.cloth("Top", &c, c2.as_deref(), p.print) };
        let trim = match &c2 {
            Some(c) if p.print.is_none() && !sari => self.trim("Trim", c),
            _ => mat,
        };
        let seed = self.p.seed as u32 + 80;
        let neck = self.b.spine[4].z;
        let (hip, waist) = (self.hip(), self.waist());
        let (low, sleeves, cut, collar);
        use Top::*;
        let tucked = self.tucked();
        // under a jacket it ends before the jacket does
        let under = !matches!(self.p.over.kind, Over::None | Over::Apron | Over::Armour | Over::Vest | Over::Haori);
        let hem = if tucked { waist - 0.018 * u } else { lerp(waist, hip, if under && p.length.is_none() { long.min(0.55) } else { long }) };
        match p.kind {
            Shirt | Blouse | PoloShirt => {
                low = hem;
                sleeves = p.sleeves.unwrap_or(if p.kind == PoloShirt { 0.50 } else { 1.0 });
                cut = Cut { base: 0.0040, fit, folds: 0.0013, hang: if tucked { 0.80 } else { 0.94 }, sleeve: 0.0036, cuff: 0.002, leg: 0.0, seed, bell: 0.0, crease: 0.0 };
                collar = 1;
            }
            Sweater | Turtleneck | LongSleeve => {
                low = hem;
                sleeves = p.sleeves.unwrap_or(1.0);
                cut = Cut { base: 0.0065, fit: fit * if p.kind == LongSleeve { 0.7 } else { 1.0 }, folds: 0.0014, hang: 0.95, sleeve: 0.0046, cuff: 0.0, leg: 0.0, seed, bell: 0.0, crease: 0.0 };
                collar = if p.kind == Turtleneck { 3 } else { 0 };
            }
            Hoodie => {
                low = lerp(waist, hip, long.max(0.4) * 1.05);
                sleeves = p.sleeves.unwrap_or(1.0);
                cut = Cut { base: 0.0085, fit: fit * 1.25, folds: 0.0021, hang: 1.03, sleeve: 0.0105, cuff: 0.0, leg: 0.0, seed, bell: 0.0, crease: 0.0 };
                collar = 4;
            }
            Sailor => {
                low = if p.length.is_none() { waist - 0.024 * u } else { hem };
                sleeves = p.sleeves.unwrap_or(0.50);
                cut = Cut { base: 0.0055, fit, folds: 0.0013, hang: 0.92, sleeve: 0.0080, cuff: 0.0, leg: 0.0, seed, bell: 0.0, crease: 0.0 };
                collar = 5;
            }
            Gakuran => {
                low = lerp(waist, hip, 1.0 * long);
                sleeves = p.sleeves.unwrap_or(0.985);
                cut = Cut { base: 0.0085, fit: fit * 0.8, folds: 0.0010, hang: 0.95, sleeve: 0.0050, cuff: 0.0, leg: 0.0, seed, bell: 0.0, crease: 0.0 };
                collar = 6;
            }
            Kurta => {
                low = if tucked { hem } else { hip };
                sleeves = p.sleeves.unwrap_or(0.97);
                cut = Cut { base: 0.0065, fit, folds: 0.0014, hang: 0.98, sleeve: 0.0070, cuff: 0.0, leg: 0.0, seed, bell: 0.0, crease: 0.0 };
                collar = 6;
            }
            Kimono => {
                low = waist - 0.020 * u;
                sleeves = p.sleeves.unwrap_or(0.90);
                cut = Cut { base: 0.0070, fit: fit * 1.1, folds: 0.0012, hang: 0.94, sleeve: 0.0100, cuff: 0.0, leg: 0.0, seed, bell: 0.032, crease: 0.0 };
                collar = 7;
            }
            Dress | Sari => {
                low = waist - 0.020 * u;
                sleeves = p.sleeves.unwrap_or(if sari { 0.38 } else { 0.34 });
                cut = Cut { base: 0.0045, fit: fit * 0.8, folds: 0.0010, hang: if sari { 0.84 } else { 0.86 }, sleeve: if sari { 0.0040 } else { 0.0085 }, cuff: 0.0, leg: 0.0, seed, bell: 0.0, crease: 0.0 };
                collar = 0;
            }
            Tank => {
                low = hem;
                sleeves = 0.0;
                cut = Cut { base: 0.0045, fit, folds: 0.0010, hang: 0.90, sleeve: 0.0, cuff: 0.0, leg: 0.0, seed, bell: 0.0, crease: 0.0 };
                collar = 0;
            }
            _ => {
                low = hem;
                sleeves = p.sleeves.unwrap_or(0.46);
                cut = Cut { base: 0.0055, fit, folds: 0.0018, hang: 0.98, sleeve: 0.0075, cuff: 0.0, leg: 0.0, seed, bell: 0.0, crease: 0.0 };
                collar = 0;
            }
        }
        let top = match collar { 3 => neck + 0.002 * u, 0 if p.kind == Tank => lerp(self.b.cap, neck, 0.30), 0 => lerp(self.b.cap, neck, lerp(0.62, 0.76, self.p.male * (1.0 - self.p.child))),
            // the panel in the V of a sailor collar closes just under the collar bones
            5 | 7 => lerp(self.b.cap, neck, 0.40), _ => lerp(self.b.cap, neck, 0.72) };
        self.wide = self.wide.max(cut.bell * u);
        self.tuck = if self.hangs() { Option::None } else { Some(waist + 0.006 * u) };
        self.inner = [cut.base + cut.folds, cut.fit];
        let e = self.shirt(&mut s, mat, &cut, low, top, sleeves, Option::None);
        self.top_at = e.at.clone();
        let space = self.space(&cut);
        let surface = space(Part::Trunk, 0.0, lerp(self.b.pit, neck, 0.5));
        match p.kind {
            Hoodie | Sweater | Turtleneck => {
                self.cuffs(&mut s, &e, 0.016, 0.0006, 0.16, trim);
                self.band(&mut s, &e.bottom, Vec3::NEG_Z, 0.020 * u, 0.0006 * u, 0.05, trim, true);
            }
            Shirt | Blouse if sleeves > 0.9 => self.cuffs(&mut s, &e, 0.018, 0.0012, 0.04, trim),
            Tank => {}
            Sailor if trim != mat => self.cuffs(&mut s, &e, 0.013, 0.0008, 0.0, trim),
            _ => self.arms_end(&mut s, &e, mat),
        }
        if trim != mat && matches!(p.kind, TShirt | LongSleeve | Jersey) {
            self.cuffs(&mut s, &e, 0.006, 0.0010, 0.0, trim);
        }
        match collar {
            0 => self.neck_band(&mut s, &e.top, 0.0085, trim),
            1 => {
                self.shirt_collar(&mut s, neck - 0.003 * u, 0.0026 * u, 0.10, trim, 1.0);
                // the strip with the buttons
                let to = if p.kind == PoloShirt { neck - 0.070 * u } else { low };
                self.patch(&mut s, 4, 26, 0.0012 * u, mat, Option::None, |x, v| { let z = lerp(to, neck - 0.012 * u, v); ((x - 0.5) * 0.017 * u / self.b.torso_row(z)[0], z, space(Part::Trunk, 0.0, z) + 0.0018 * u) });
                let g = self.trim("Buttons", "#e9e4da");
                for i in 0..if p.kind == PoloShirt { 0 } else { 6 } {
                    let z = lerp(neck - 0.03 * u, waist + 0.02 * u, i as f32 / 5.0);
                    let q = self.on(0.0, z, space(Part::Trunk, 0.0, z) + 0.002 * u);
                    self.button(&mut s, q, self.away(q), 0.0028 * u, g);
                }
            }
            3 => {
                self.band(&mut s, &e.top, vec3(0.0, -0.18, 1.0).normalize(), 0.022 * u, 0.0010 * u, 0.02, trim, false);
            }
            4 => self.hood(&mut s, neck, surface, mat, trim),
            6 => {
                // stands up around the neck
                let high = if p.kind == Gakuran { 0.024 } else { 0.014 };
                self.band(&mut s, &e.top, vec3(0.0, -0.16, 1.0).normalize(), high * u, 0.0010 * u, 0.05, trim, false);
                let g = self.trim("Buttons", if p.kind == Gakuran { "#e3b64a" } else { "#8a6a4a" });
                let (from, to, n) = if p.kind == Gakuran { (neck - 0.026 * u, lerp(low, waist, 0.4), 5) } else { (neck - 0.024 * u, neck - 0.075 * u, 3) };
                self.patch(&mut s, 3, 24, 0.0012 * u, mat, Option::None, |x, v| { let z = lerp(to - 0.012 * u, neck - 0.012 * u, v); ((x - 0.5) * 0.018 * u / self.b.torso_row(z)[0], z, space(Part::Trunk, 0.0, z) + 0.0016 * u) });
                for i in 0..n {
                    let z = lerp(from, to, i as f32 / (n - 1) as f32);
                    let q = self.on(0.0, z, space(Part::Trunk, 0.0, z) + 0.002 * u);
                    self.button(&mut s, q, self.away(q), if p.kind == Gakuran { 0.0052 } else { 0.0028 } * u, g);
                }
                if p.kind == Kurta && !tucked {
                    let end = lerp(self.b.hip.z, self.b.knee.z, 0.80 * long);
                    self.slit_tail(&mut s, mat, low + 0.010 * u, end, space(Part::Trunk, FRAC_PI_2, low));
                }
            }
            7 => {
                let inner = self.trim("Inner Collar", "#fbfbfd");
                let band = match &c2 { Some(c) if p.print.is_none() => self.trim("Collar", c), _ => mat };
                self.crossed(&mut s, neck, waist, band, inner, &space);
            }
            5 => {
                self.neck_band(&mut s, &e.top, 0.0045, mat);
                self.sailor_collar(&mut s, neck, surface, trim, c2.as_deref().unwrap_or("#26365f"));
            }
            _ => {}
        }
        if p.kind == PoloShirt {
            // three buttons
            let g = self.trim("Buttons", "#e9e4da");
            for i in 0..3 {
                let z = neck - (0.024 + 0.018 * i as f32) * u;
                let q = self.on(0.0, z, space(Part::Trunk, 0.0, z) + 0.002 * u);
                self.button(&mut s, q, self.away(q), 0.0028 * u, g);
            }
        }
        if p.kind == Hoodie {
            // pocket
            let z = lerp(low, self.b.spine[1].z, 0.12);
            self.patch(&mut s, 11, 7, 0.002 * u, mat, Option::None, |x, v| {
                let k = x * 2.0 - 1.0;
                let q = z + v * 0.062 * u;
                let w = 0.62 * (1.0 - 0.28 * smoothstep(0.25, 0.95, v));
                (k * w, q, space(Part::Trunk, k * w, q) + 0.0022 * u)
            });
        }
        if matches!(p.print, Some(Print::Star | Print::Heart | Print::Number)) {
            // the sign sits in the middle of the picture; everything else shows its plain corner
            let mid = lerp(self.b.pit, self.b.spine[2].z, 0.35);
            let half = paint::SIGN * 0.042 * u;
            let Shape { verts, faces } = &mut s;
            for f in faces.iter_mut().filter(|f| f.mat == mat) {
                let q = f.v.map(|i| (vec2(verts[i as usize].p.x, verts[i as usize].p.z - mid) / half, e.at.get(i as usize)));
                let on = q.iter().all(|(q, at)| q.abs().max_element() < 1.0 && matches!(at, Some((Part::Trunk, a, _)) if a.cos() > 0.0));
                f.uv = q.map(|(q, _)| if on { q * 0.5 + 0.5 } else { Vec2::splat(0.02) });
            }
        }
        let end = if sleeves > 0.0 { sleeves * 2.0 } else { 0.0 };
        self.hide.arms = self.hide.arms.max(end - 0.06);
        self.hide.trunk = [self.hide.trunk[0].min(low + 0.01 * u), self.hide.trunk[1].max(top - 0.012 * u)];
        if p.kind == Tank {
            self.hide.trunk[1] = self.b.pit;
        }
        self.out.push(("Top".into(), s));
        match p.kind {
            Dress => {
                // the seam at the waist
                let mut s = Shape::default();
                let m = self.trim("Waistband", c2.as_deref().filter(|_| p.print.is_none()).unwrap_or(&c));
                self.girdle(&mut s, waist + 0.004 * u, 0.018 * u, 0.0020 * u, m);
                self.out.push(("Waistband".into(), s));
            }
            Kimono => {
                let mut s = Shape::default();
                let m = self.trim("Obi", c2.as_deref().unwrap_or("#d8a24a"));
                let broad = self.p.male < 0.6;
                let z = waist + if broad { 0.020 } else { -0.004 } * u;
                self.girdle(&mut s, z, if broad { 0.066 } else { 0.026 } * u, 0.0045 * u, m);
                if broad {
                    let at = self.on(PI, z + 0.012 * u, self.worn(z)(PI) + 0.012 * u);
                    self.bow(&mut s, at, Vec3::Y, 0.058 * u, 1.1, m, self.b.skin_at(at));
                }
                self.out.push(("Obi".into(), s));
            }
            Sari => {
                let mut s = Shape::default();
                let m = self.cloth("Pallu", &c, c2.as_deref().or(Some("#e3b64a")), Some(p.print.unwrap_or(Print::Border)));
                self.pallu(&mut s, m, waist);
                self.out.push(("Pallu".into(), s));
            }
            _ => {}
        }
    }
    /// Two bands that cross on the chest, the left one on top, with a white layer inside.
    fn crossed(&self, s: &mut Shape, neck: f32, waist: f32, mat: u16, inner: u16, space: &dyn Fn(Part, f32, f32) -> f32) {
        let u = self.u();
        // angle and height of the inner edge from the back of the neck down to the belt
        let line = Path::new(&[(PI, 0.004), (2.1, 0.003), (1.05, -0.006), (0.46, -0.028), (0.0, -0.060), (-0.42, -0.105), (-0.95, (waist - neck) / u + 0.012)].map(|(a, z)| vec3(a, z * 9.0, 0.0)));
        self.patch(s, 9, 8, 0.001 * u, inner, None, |x, v| { let (a, z) = ((x - 0.5) * 1.3, neck + lerp(-0.062, -0.012, v) * u); (a, z, space(Part::Trunk, a, z) + 0.0012 * u) });
        for (m, lift) in [(-1.0f32, 0.0030), (1.0, 0.0062)] {
            for (w0, w1, up, look) in [(-0.0075, 0.004, 0.0, inner), (0.0, 0.0235, 0.0012, mat)] {
                // the cloth below shows only at the neck
                let part = if look == inner { 0.60 } else if m < 0.0 { 0.68 } else { 1.0 };
                self.patch(s, 5, 40, 0.0014 * u, look, None, |x, v| {
                    let v = v * part;
                    let (p, d) = (line.at(v), line.dir(v));
                    // across the band: away from the neck
                    let r = self.b.torso_row(neck - 0.05 * u)[0] / u;
                    let side = vec2(d.y / 9.0, -d.x * r).normalize_or(Vec2::NEG_Y);
                    let w = lerp(w0, w1, x);
                    let side = if side.y > 0.0 { -side } else { side };
                    let (a, z) = (p.x + side.x * w / r * if v > 0.5 { -1.0 } else { -1.0 }, neck + (p.y / 9.0 + side.y * w) * u);
                    (a * m, z, space(Part::Trunk, a, z.min(neck)).max(0.004 * u) + (lift + up) * u)
                });
            }
        }
    }
    /// The free end of a sari: from the right hip across the chest over the left shoulder.
    fn pallu(&mut self, s: &mut Shape, mat: u16, waist: f32) {
        let u = self.u();
        let b = self.b;
        let cap = b.cap;
        // upper and lower edge: angle, height, then over the shoulder and down the back
        let front = |a: f32, z: f32| b.torso(a, z, self.worn(z)(a) + 0.007 * u);
        let top_at = |x: f32| { let mut z = cap; while z < b.spine[4].z && b.torso_row(z)[0] > x { z += 0.002 * u; } vec3(x, 0.010 * u, z + 0.011 * u) };
        let w = b.torso_row(cap)[0];
        let behind = |x: f32, z: f32| { let far = b.torso_row(z.clamp(b.pit, cap)); vec3(x, far[3] + far[2] + self.worn(z.max(waist + 0.03 * u))(PI).max(0.0) + 0.012 * u, z) };
        let end = lerp(b.hip.z, b.knee.z, 0.55);
        let edge = |hi: bool| {
            let (a0, z0, z1, x) = if hi { (-1.35, waist + 0.055 * u, b.pit + 0.022 * u, w * 0.62) } else { (-1.45, waist - 0.012 * u, waist + 0.030 * u, w * 1.18) };
            Path::new(&[front(a0, z0), front(-0.75, lerp(z0, z1, 0.42)), front(if hi { -0.05 } else { 0.15 }, z1), front(if hi { 0.42 } else { 0.95 }, lerp(z1, cap, 0.62)), top_at(x), behind(x * 0.98, cap - 0.045 * u), behind(x, b.pit - 0.06 * u), behind(x * 1.02, waist), behind(x * 1.04, end)])
        };
        let (hi, lo) = (edge(true), edge(false));
        let tail: Vec<Vec3> = [0.70, 0.80, 0.90, 1.0].iter().map(|t| hi.at(*t).lerp(lo.at(*t), 0.5)).collect();
        let chain = self.rig.chain("Pallu", b::UPPER, &tail, Some(Swing { stiffness: 1.0, drag: 0.45, gravity: 0.2, radius: 0.01 * u, limit: 0.0 }));
        // everywhere outside of the blouse
        let far: Vec<_> = (0..24).map(|i| self.worn(lerp(waist - 0.02 * u, cap, i as f32 / 23.0))).collect();
        let clear = |p: Vec3| {
            let [w, f, back, y, n] = b.torso_row(p.z);
            let d = if p.y < y { f } else { back };
            let a = spow(p.x / w, n * 0.5).atan2(-spow((p.y - y) / d, n * 0.5));
            let k = ((p.z - waist + 0.02 * u) / (cap - waist + 0.02 * u) * 23.0).clamp(0.0, 23.0) as usize;
            let q = b.torso(a, p.z, far[k](a).max(far[(k + 1).min(23)](a)) + 0.0055 * u);
            let (l, m) = (vec2(p.x, p.y - y).length(), vec2(q.x, q.y - y).length());
            if l < m && p.z < cap { vec3(p.x * m / l.max(1e-4), y + (p.y - y) * m / l.max(1e-4), p.z) } else { p }
        };
        let mut t = Shape::default();
        t.sheet(17, 56, false, mat, |x, v| vec2(v * 2.0, x), |x, v| {
            let p = clear(lo.at(v).lerp(hi.at(v), x));
            // small folds along the cloth
            let n = (p - b.spine[2] * vec3(1.0, 1.0, 0.0) - Vec3::Z * p.z).normalize_or(Vec3::NEG_Y);
            let p = p + n * 0.0030 * u * (x * 26.0).sin() * smoothstep(0.0, 0.15, v);
            Vert::new(p, if v > 0.7 { hang(Skin::one(b::UPPER), &chain, (v - 0.7) / 0.3) } else { b.skin_at(p) })
        });
        let k = 17 * 14 + 8;
        if t.normals()[k].y > 0.0 {
            t.flip();
        }
        t.thicken(None, |_| 0.0022 * u);
        s.add(&t);
    }
    /// The lower part of a long shirt, open at the sides.
    fn slit_tail(&mut self, s: &mut Shape, mat: u16, z0: f32, z1: f32, out: f32) {
        let u = self.u();
        let mut t = Shape::default();
        self.skirt(&mut t, mat, z0, z1, 0.020 * u, 0, 0.0030 * u, out, "Shirt Tail");
        let v = t.verts.clone();
        let mid = lerp(z0, z1, 0.35);
        t.faces.retain(|f| {
            let c = f.v.iter().map(|i| v[*i as usize].p).sum::<Vec3>() / 4.0;
            c.z > mid || (c.y - 0.01 * u).abs() > 0.010 * u * smoothstep(mid, z1, c.z)
        });
        t.tidy();
        s.add(&t);
    }

    fn sailor_collar(&mut self, s: &mut Shape, neck: f32, out: f32, mat: u16, color: &str) {
        let u = self.u();
        let low = lerp(self.b.spine[3].z, neck, 0.06);
        let stripe = self.trim("Stripe", if paint::screen(hex(color)).element_sum() > 2.0 { "#26365f" } else { "#ffffff" });
        // half of the collar: v from the V at the front over the shoulder to the back
        let place = move |v: f32, x: f32| {
            let a = lerp(0.0, PI, v);
            let inner = lerp(low, neck + 0.004 * u, smoothstep(0.0, 0.40, v));
            let outer = if v < 0.30 { lerp(low - 0.004 * u, neck - 0.045 * u, smoothstep(0.0, 0.30, v)) } else { lerp(neck - 0.045 * u, neck - 0.105 * u, smoothstep(0.52, 0.68, v)) };
            (a, lerp(inner, outer, x))
        };
        let b = self.b;
        let lay = move |a: f32, z: f32, extra: f32| {
            let mut p = b.torso(a, z, out + extra * u);
            // over the shoulder the cloth keeps a straight line to the back
            let over = smoothstep(b.cap + 0.01 * u, b.cap - 0.05 * u, z);
            p.y += if p.y > 0.0 { 0.004 * u * over } else { 0.0 };
            p
        };
        // the blouse bulges over the shoulder when the arm hangs down: more air there
        let air = |v: f32, x: f32| 0.0060 * x * x * smoothstep(0.10, 0.24, v) * smoothstep(0.62, 0.48, v);
        for side in [1.0f32, -1.0] {
            let mut t = Shape::default();
            t.sheet(9, 30, false, mat, |u, v| vec2(u, v), |x, v| {
                let (a, z) = place(v, x);
                let p = lay(a, z, 0.0045 - 0.0015 * x + air(v, x)) * vec3(side, 1.0, 1.0);
                Vert::new(p, b.skin_at(p))
            });
            for x in [0.84f32] {
                t.sheet(2, 30, false, stripe, |u, v| vec2(u, v), |w, v| {
                    let (a, z) = place(v, x + 0.045 * (w - 0.5));
                    let p = lay(a, z, 0.0052 - 0.0015 * x + air(v, x)) * vec3(side, 1.0, 1.0);
                    Vert::new(p, b.skin_at(p)).line(0.0)
                });
            }
            let n = t.normals();
            if n[4].y > 0.0 {
                t.flip();
            }
            let mut c = Shape::default();
            c.verts = t.verts.clone();
            c.faces = t.faces.iter().filter(|f| f.mat == mat).copied().collect();
            c.tidy();
            c.thicken(None, |_| 0.0025 * u);
            s.add(&c);
            t.faces.retain(|f| f.mat == stripe);
            t.tidy();
            s.add(&t);
        }
    }
    /// The hood of a hoodie with its cords: lying on the back like a bag, open at the top.
    fn hood(&mut self, s: &mut Shape, neck: f32, out: f32, mat: u16, cord: u16) {
        let u = self.u();
        let b = self.b;
        let mut t = Shape::default();
        // across: from the front around the neck; along: out of the bag over its rim and down the back
        //            how far out, how high: in front ................ behind
        let rows: [([f32; 2], [f32; 2]); 9] = [
            ([0.002, -0.016], [0.004, -0.030]), ([0.003, -0.004], [0.007, -0.004]), ([0.005, 0.007], [0.020, 0.018]), ([0.009, 0.012], [0.034, 0.028]), ([0.0135, 0.009], [0.045, 0.021]),
            ([0.0165, 0.000], [0.050, -0.004]), ([0.0165, -0.011], [0.047, -0.036]), ([0.0135, -0.020], [0.035, -0.064]), ([0.009, -0.026], [0.014, -0.080]),
        ];
        t.sheet(49, rows.len(), false, mat, |x, v| vec2(x, v), |x, v| {
            let a = lerp(0.13, TAU - 0.13, x);
            let back = (0.5 - 0.5 * a.cos()).powf(1.7);
            let (f, k) = rows[(v * (rows.len() - 1) as f32).round() as usize];
            let (o, h) = (lerp(f[0], k[0], back), lerp(f[1], k[1], back));
            // the seam in the middle of the back makes a corner
            let point = 1.0 + 0.10 * bell((a - PI) / 0.30);
            let z = neck + h * u;
            let q = b.torso(a, z.clamp(neck - 0.045 * u, neck - 0.010 * u), out * 0.6);
            let d = vec3(q.x, q.y - 0.012 * u, 0.0).normalize_or(Vec3::Y);
            let wrinkle = 0.0022 * u * (a * 7.0 + v * 5.0).sin() * back;
            let p = vec3(q.x, q.y, z) + d * (o * u * point + wrinkle);
            Vert::new(p, Skin::one(b::UPPER).mix(Skin::one(b::NECK), 0.18 * (1.0 - back)))
        });
        let n = t.normals();
        // the outer side looks away from the neck
        if n[5 * 49 + 24].y < 0.0 {
            t.flip();
        }
        t.thicken(None, |_| 0.0030 * u);
        s.add(&t);
        for side in [1.0f32, -1.0] {
            let start = b.torso(0.24 * side, neck - 0.024 * u, out + 0.010 * u);
            let pts: Vec<Vec3> = (0..5).map(|i| { let z = neck - (0.024 + 0.016 * i as f32) * u; let q = b.torso(0.24 * side, z, out + (0.0085 - 0.0010 * i as f32) * u); vec3(start.x, q.y, z) }).collect();
            let path = Path::new(&pts);
            Tube { path: &path, up: &|_| Vec3::NEG_Y, cols: 6, rows: 8, mat: cord }.add(s, |v| Vec2::splat(0.0021 * u * if v > 0.86 { 1.7 } else { 1.0 }), |v| b.skin_at(path.at(v)));
        }
    }

    pub fn over(&mut self) {
        let u = self.u();
        let p = self.p.over.clone();
        use Over::*;
        if p.kind == None {
            return;
        }
        self.tuck = Option::None;
        let c = p.color.clone().unwrap_or("#26365f".into());
        let fit = p.fit.unwrap_or(1.0);
        let long = p.length.unwrap_or(1.0);
        let mut s = Shape::default();
        let mat = self.cloth("Over", &c, p.color2.as_deref(), p.print);
        let trim = match &p.color2 {
            Some(c) if p.print.is_none() => self.trim("OverTrim", c),
            _ => mat,
        };
        let seed = self.p.seed as u32 + 120;
        let neck = self.b.spine[4].z;
        let (hip, waist) = (self.hip(), self.waist());
        if matches!(p.kind, Apron | Armour) {
            if p.kind == Apron { self.apron(&mut s, mat, trim, long) } else { self.armour(&mut s, mat, trim) }
            self.out.push(("Over".into(), s));
            return;
        }
        let sleeves = p.sleeves.unwrap_or(match p.kind { Vest => 0.0, Haori => 0.90, _ => 0.985 });
        let (low, cut) = match p.kind {
            Vest => (lerp(waist, hip, 0.35 * long), Cut { base: 0.0085, fit: 0.7, folds: 0.0008, hang: 0.90, sleeve: 0.0, cuff: 0.0, leg: 0.0, seed, bell: 0.0, crease: 0.0 }),
            Bomber | Jacket => (lerp(waist, hip, 0.75 * long), Cut { base: 0.0095, fit: fit * 1.0, folds: 0.0020, hang: 0.97, sleeve: 0.0070, cuff: 0.0035, leg: 0.0, seed, bell: 0.0, crease: 0.0 }),
            Haori => (hip, Cut { base: 0.0120, fit: fit * 1.0, folds: 0.0014, hang: 1.0, sleeve: 0.0120, cuff: 0.0, leg: 0.0, seed, bell: 0.040, crease: 0.0 }),
            Cardigan => (lerp(waist, hip, 1.25 * long), Cut { base: 0.0100, fit: fit * 1.1, folds: 0.0017, hang: 1.0, sleeve: 0.0100, cuff: 0.0, leg: 0.0, seed, bell: 0.0, crease: 0.0 }),
            _ => (lerp(waist, hip, 1.0 * long.min(1.2)), Cut { base: 0.0085, fit: fit * 0.6, folds: 0.0013, hang: 0.86, sleeve: 0.0036, cuff: 0.0, leg: 0.0, seed, bell: 0.0, crease: 0.0 }),
        };
        let cut = self.around(cut);
        // the V of the front: where it closes, how wide it is at the neck
        let button = match p.kind { Vest => lerp(self.b.pit, waist, 0.30), Blazer => lerp(self.b.pit, waist, 0.62), Coat | LongCoat | LabCoat => lerp(self.b.pit, waist, 0.35), Haori => low - 0.01 * u, Cardigan => lerp(self.b.pit, waist, 0.8), _ => lerp(self.b.pit, waist, 0.15) };
        let wide = match p.kind { Bomber | Jacket => 0.40, Haori => 0.52, Cardigan => 0.50, _ => 0.56 };
        let gape = match p.kind { LabCoat | Jacket | Bomber => 0.20, Coat | LongCoat => 0.05, Haori => 0.34, _ => 0.0 };
        let edge = move |z: f32| gape + (wide - gape) * smoothstep(button, neck + 0.004 * u, z) + 0.10 * smoothstep(button - 0.01 * u, low, z) * (gape == 0.0) as u8 as f32;
        let top = lerp(self.b.cap, neck, 0.66);
        self.wide = self.wide.max(cut.bell * u);
        let e = self.shirt(&mut s, mat, &cut, low, top, sleeves, Some(&edge));
        if sleeves > 0.0 && p.kind != Jacket {
            self.arms_end(&mut s, &e, mat);
        }
        let space = self.space(&cut);
        let flat = space(Part::Trunk, 0.3, self.b.pit);
        let brass = self.trim("OverButtons", if p.kind == Cardigan { "#8a6a4a" } else { "#d8b24e" });
        if p.kind == Jacket {
            // a collar that lies open, a row of buttons, pockets on the chest
            self.cuffs(&mut s, &e, 0.020, 0.0008, 0.04, trim);
            self.belt(&mut s, low - 0.002 * u, 0.012, space(Part::Trunk, FRAC_PI_2, low), trim);
            self.lapels(&mut s, lerp(button, neck, 0.35), neck + 0.002 * u, flat, &edge, 0.30, trim);
            self.shirt_collar(&mut s, neck - 0.005 * u, 0.0085 * u, 0.50, trim, 1.45);
            for i in 0..5 {
                let z = lerp(low + 0.02 * u, button, i as f32 / 4.0);
                let q = self.on(-(edge(z) + 0.045), z, space(Part::Trunk, 0.0, z) + 0.0012 * u);
                self.button(&mut s, q, self.away(q), 0.0040 * u, brass);
            }
            for side in [1.0f32, -1.0] {
                let z = lerp(self.b.pit, self.b.cap, 0.10);
                for (half, high, down, lift) in [(0.21, 0.042, 0.0, 0.0022), (0.225, 0.013, -0.017, 0.0040)] {
                    self.patch(&mut s, 6, 5, 0.0018 * u, mat, Option::None, |x, v| { let a = side * (0.74 + half * (x * 2.0 - 1.0)); let q = z - down * u + (v - 0.5) * high * u - 0.004 * u * (1.0 - (2.0 * x - 1.0).abs()) * (1.0 - v); (a, q, space(Part::Trunk, a, q) + lift * u) });
                }
            }
        } else if p.kind == Bomber {
            self.cuffs(&mut s, &e, 0.014, 0.0006, 0.30, trim);
            self.belt(&mut s, low - 0.006 * u, 0.020, space(Part::Trunk, FRAC_PI_2, low) - 0.002 * u, trim);
            self.shirt_collar(&mut s, neck - 0.006 * u, 0.0080 * u, 0.42, trim, 1.05);
        } else if p.kind == Haori {
            // a plain band down both edges
            self.lapels(&mut s, low + 0.002 * u, neck + 0.002 * u, flat, &edge, 0.17, trim);
            self.shirt_collar(&mut s, neck - 0.010 * u, 0.0075 * u, 0.60, trim, 0.55);
        } else if p.kind != Vest {
            self.lapels(&mut s, button - 0.004 * u, neck + 0.002 * u, flat, &edge, if p.kind == Cardigan { 0.16 } else { 0.42 }, trim);
            self.shirt_collar(&mut s, neck - 0.008 * u, 0.0075 * u, 0.70, trim, 0.90);
        }
        if !matches!(p.kind, Bomber | Jacket | LabCoat | Haori) {
            for i in 0..if p.kind == Blazer { 2 } else { 4 } {
                let z = button - (0.012 + 0.034 * i as f32) * u;
                if z < low + 0.01 * u {
                    break;
                }
                let q = self.on(0.03, z, space(Part::Trunk, 0.0, z) + 0.001 * u);
                self.button(&mut s, q, self.away(q), 0.0044 * u, brass);
            }
        }
        if matches!(p.kind, Coat | LongCoat | LabCoat | Haori) {
            let end = match p.kind { LongCoat => lerp(self.b.knee.z, self.b.ankle.z, 0.72 * long), Haori => lerp(self.b.hip.z, self.b.knee.z, 0.45 * long), _ => lerp(self.b.hip.z, self.b.knee.z, 0.92 * long) };
            let end = end.max(self.b.ankle.z + 0.02 * u);
            self.coat_tail(&mut s, mat, low + 0.012 * u, end, space(Part::Trunk, FRAC_PI_2, low), gape.max(0.10));
        }
        // pockets
        if !matches!(p.kind, Vest | Haori) {
            for side in [1.0f32, -1.0] {
                let z = lerp(low, waist, 0.45);
                self.patch(&mut s, 5, 3, 0.002 * u, mat, Option::None, |x, v| { let a = side * (0.50 + 0.42 * x); let q = z + (v - 0.5) * 0.012 * u; (a, q, space(Part::Trunk, a, q) + 0.0024 * u) });
            }
        }
        self.hide.arms = self.hide.arms.max(sleeves * 2.0 - 0.06);
        // cloth below that nobody sees goes, so that it cannot come through
        let at = std::mem::take(&mut self.top_at);
        if let Some((_, t)) = self.out.iter_mut().find(|o| o.0 == "Top") {
            let gone = |i: u32| match at.get(i as usize) {
                Some((Part::Trunk, a, z)) => *z > low + 0.03 * u && *z < neck - 0.03 * u && wrap(*a).abs() > edge(*z) + 0.30,
                Some((Part::Arm, _, t)) => *t < sleeves * 2.0 - 0.14 && (sleeves > 0.0 || *t < 0.0),
                _ => false,
            };
            t.faces.retain(|f| !f.v.iter().all(|i| gone(*i)));
            t.tidy();
        }
        self.out.push(("Over".into(), s));
    }
    fn apron(&mut self, s: &mut Shape, mat: u16, trim: u16, long: f32) {
        let u = self.u();
        let waist = self.waist() + 0.004 * u;
        let top = lerp(self.b.pit, self.b.cap, 0.15);
        let far: Vec<_> = (0..12).map(|i| self.worn(lerp(waist, top, i as f32 / 11.0))).collect();
        self.patch(s, 11, 12, 0.002 * u, mat, None, |x, v| {
            let a = (x * 2.0 - 1.0) * lerp(0.95, 0.62, v);
            (a, lerp(waist, top, v), far[(v * 11.0).round() as usize](a) + 0.004 * u)
        });
        // straps to the neck
        for m in [1.0f32, -1.0] {
            let pts: Vec<Vec3> = (0..5).map(|i| { let t = i as f32 / 4.0; let (a, z) = (m * lerp(0.55, 0.85, t), lerp(top - 0.004 * u, self.b.spine[4].z - 0.004 * u, t)); self.on(a, z, self.worn(z)(a) + 0.005 * u) }).collect();
            let path = Path::new(&pts);
            Tube { path: &path, up: &|_| Vec3::NEG_Y, cols: 6, rows: 12, mat: trim }.add(s, |_| vec2(0.0075, 0.0018) * u, |v| self.b.skin_at(path.at(v)));
        }
        // the skirt part goes over whatever hangs there
        let mut t = Shape::default();
        let end = lerp(self.b.hip.z, self.b.knee.z, 0.80 * long);
        let (flare, out) = match self.below { Some([z0, z1, f, d, o]) => (f * ((z0 - end) / (z0 - z1)).clamp(0.2, 1.2).powf(1.7) + d, o + 0.006 * u), Option::None => (0.022 * u, self.worn(self.b.spine[0].z)(1.0) + 0.006 * u) };
        self.skirt(&mut t, mat, waist, end, flare, 0, 0.0025 * u, out, "Apron");
        let v = t.verts.clone();
        t.faces.retain(|f| {
            let c = f.v.iter().map(|i| v[*i as usize].p).sum::<Vec3>() / 4.0;
            c.x.atan2(-(c.y - 0.01 * u)).abs() < 1.30
        });
        t.tidy();
        s.add(&t);
        self.girdle(s, waist, 0.014 * u, 0.0045 * u, trim);
        let at = self.on(PI, waist, self.worn(waist)(PI) + 0.010 * u);
        self.bow(s, at, Vec3::Y, 0.034 * u, 1.5, trim, self.b.skin_at(at));
    }
    /// Breastplate, plates on shoulders and hips, guards on forearms and shins.
    fn armour(&mut self, s: &mut Shape, mat: u16, trim: u16) {
        let u = self.u();
        for m in [mat, trim] {
            let f = &mut self.shelf.looks[m as usize].1;
            f.shine = Some(([1.0; 3], 0.10));
            f.shift = 0.12;
        }
        let b = self.b;
        let waist = self.waist() + 0.012 * u;
        let cut = Cut { base: 0.0125, fit: 0.5, folds: 0.0, hang: 0.90, sleeve: 0.0, cuff: 0.0, leg: 0.0, seed: 1, bell: 0.0, crease: 0.0 };
        let cut = self.around(cut);
        let e = self.shirt(s, mat, &cut, waist, lerp(b.cap, b.spine[4].z, 0.35), 0.0, None);
        self.band(s, &e.bottom, Vec3::NEG_Z, 0.012 * u, 0.0020 * u, 0.0, trim, true);
        self.neck_band(s, &e.top, 0.010, trim);
        let space = self.space(&cut);
        // a ridge down the middle
        self.patch(s, 5, 18, 0.002 * u, trim, None, |x, v| { let z = lerp(waist + 0.01 * u, b.cap - 0.012 * u, v); let k = x * 2.0 - 1.0; (k * 0.11 * smoothstep(0.0, 0.15, v), z, space(Part::Trunk, 0.0, z) + (0.0015 + 0.004 * (1.0 - k * k)) * u) });
        // hip plates
        for a in [0.52f32, 1.55, 2.6, -0.52, -1.55, -2.6] {
            let (hi, lo) = (waist - 0.004 * u, b.hip.z - 0.030 * u);
            let far = self.worn(b.spine[0].z);
            self.patch(s, 7, 9, 0.003 * u, mat, None, |x, v| { let k = x * 2.0 - 1.0; let z = lerp(lo + 0.016 * u * k * k, hi, v); (a + k * 0.47, z, far(a + k * 0.47).max(0.008 * u) + lerp(0.018, 0.006, v) * u) });
        }
        let (along, up) = ((b.elbow - b.shoulder).normalize(), b.arm_turn * Vec3::Z);
        let r = b.arm_radius(0.1)[1].max(b.arm_radius(0.1)[0]);
        for side in 0..2 {
            let m = if side == 0 { Vec3::ONE } else { vec3(-1.0, 1.0, 1.0) };
            let own = |sk: Skin| if side == 1 { Skin(sk.0.map(|(b, w)| (other(b), w))) } else { sk };
            // three plates over the shoulder, each below the last
            for i in (0..3).rev() {
                let (t0, t1) = ([-0.022, 0.020, 0.042][i] * u, [0.030, 0.052, 0.074][i] * u);
                let grow = [0.020, 0.016, 0.012][i] * u;
                let mut t = Shape::default();
                t.sheet(17, 7, false, if i == 0 { trim } else { mat }, |x, v| vec2(x, v), |x, v| {
                    let f = (x * 2.0 - 1.0) * 1.45;
                    let k = lerp(0.70, 1.0, smoothstep(0.0, 0.8, v));
                    let q = b.shoulder + along * lerp(t0, t1, v) + (up * f.cos() + Vec3::NEG_Y * f.sin()) * (r + grow) * if i == 0 { k } else { 1.0 };
                    Vert::new(q * m, own(Skin::one(b::SHOULDER).mix(Skin::one(b::ARM), [0.35, 0.65, 0.9][i])))
                });
                let c = (b.shoulder + along * 0.02 * u) * m;
                let n = t.normals();
                if t.verts.iter().zip(&n).map(|(v, n)| (v.p - c).dot(*n)).sum::<f32>() < 0.0 {
                    t.flip();
                }
                t.thicken(None, |_| 0.004 * u);
                s.add(&t);
            }
            // forearm
            let first = s.faces.len();
            let rows = [(1.24, 0.004), (1.25, 0.0085), (1.55, 0.0075), (1.86, 0.0070), (1.87, 0.003)];
            let ids: Vec<Vec<u32>> = rows.iter().map(|(t, o)| (0..ARM_RING).map(|i| s.vert(Vert::new(b.arm(i as f32 / ARM_RING as f32 * TAU, *t, (o + 0.0035) * u) * m, own(b.skin_arm(*t))))).collect()).collect();
            s.net(&ids, true, mat, |x, v| vec2(x, v));
            if side == 1 {
                flip_from(s, first);
            }
        }
        self.hide.trunk[1] = self.hide.trunk[1].max(b.cap);
    }
    /// The lower part of a coat, open at the front.
    fn coat_tail(&mut self, s: &mut Shape, mat: u16, z0: f32, z1: f32, out: f32, gap: f32) {
        let mut t = Shape::default();
        let u = self.u();
        self.slit = gap;
        self.skirt(&mut t, mat, z0, z1, 0.055 * u, 0, 0.0045 * u, out + 0.001 * u, "Coat");
        self.slit = 0.0;
        // cut the front between the two edges
        let v = t.verts.clone();
        let edge = |z: f32| { let q = self.b.torso(gap * 0.98, z.max(lerp(self.b.split, self.b.spine[0].z, 0.45)), out + 0.001 * u); (q.x.abs() - 0.0002 * u, q.y) };
        t.faces.retain(|f| {
            let c = f.v.iter().map(|i| v[*i as usize].p).sum::<Vec3>() / 4.0;
            // the same share of the way out from the middle line as the edge itself
            let (x, y) = edge(c.z);
            !(c.y < 0.0 && c.x.abs() * (y - 0.010 * u).abs() < x * (c.y - 0.010 * u).abs())
        });
        t.tidy();
        s.add(&t);
    }

    pub fn feet(&mut self) {
        let u = self.u();
        let f = self.b.foot;
        // socks and tights
        let k = self.p.socks.clone();
        use Socks as K;
        let from: f32 = match k.kind { K::None => 9.0, K::Ankle => 1.86, K::Crew => 1.62, K::Knee => 1.13, K::Over => 0.72, K::Tights => -0.1 };
        // inside of long trousers nobody sees more than the ankle
        let from = if self.hide.legs > 1.7 && k.kind != K::Tights { from.max(1.86) } else { from };
        let mut s = Shape::default();
        let ring = LEG_RING;
        let leg = |s: &mut Shape, mat: u16, from: f32, out: &dyn Fn(f32, f32) -> f32, side: usize| -> Vec<Vec<u32>> {
            let m = if side == 0 { Vec3::ONE } else { vec3(-1.0, 1.0, 1.0) };
            let rows = (((2.0 - from) * 18.0).ceil() as usize).max(3);
            let first = s.faces.len();
            let ids: Vec<Vec<u32>> = (0..=rows)
                .map(|r| {
                    let t = lerp(from, 2.0, r as f32 / rows as f32);
                    (0..ring)
                        .map(|i| {
                            let a = i as f32 / ring as f32 * TAU;
                            let sk = self.b.skin_leg(t);
                            let sk = if side == 1 { Skin(sk.0.map(|(b, w)| (other(b), w))) } else { sk };
                            s.vert(Vert::new(self.b.leg(a, t, out(a, t)) * m, sk))
                        })
                        .collect()
                })
                .collect();
            s.net(&ids, true, mat, |x, v| vec2(x, 1.0 - v));
            if side == 0 {
                flip_from(s, first);
            }
            ids
        };
        if k.kind == K::Tights {
            let mat = self.cloth("Socks", k.color.as_deref().unwrap_or("#23232c"), k.color2.as_deref(), k.print);
            let e = self.b.cover(&mut s, &Fit { mat, bottom: 0.0, top: self.waist() - 0.03 * u, sleeves: 0.0, legs: Some(2.0), out: &|_, _, _| 0.0014 * u, rows: [10, 4, 30], open: None });
            for side in 0..2 {
                self.b.foot(&mut s, &e.legs[side], side == 1, mat, 0.0014 * u);
            }
            self.hide.legs = 2.0;
            self.hide.legs_low = 0.0;
        } else if k.kind != K::None {
            let mat = self.cloth("Socks", k.color.as_deref().unwrap_or("#f6f6f8"), k.color2.as_deref(), k.print);
            for side in 0..2 {
                let ids = leg(&mut s, mat, from, &|_, t| (0.0017 + 0.0016 * smoothstep(from + 0.05, from, t)) * u, side);
                self.hem(&mut s, &ids[0], true, Vec3::Z, 0.0016 * u, 0.01 * u, mat, side == 1);
                self.b.foot(&mut s, ids.last().unwrap(), side == 1, mat, 0.0016 * u);
            }
            self.hide.legs_low = from + 0.03;
        }
        let p = self.p.shoes.clone();
        use Shoes as S;
        let color = p.color.clone().unwrap_or(match p.kind { S::Loafers => "#4a2c20", S::Sneakers => "#f2f2f4", S::Boots | S::HighBoots => "#3a2a24", _ => "#7a4b32" }.into());
        if p.kind != S::None {
            let mat = self.cloth("Shoes", &color, None, None);
            let sole = self.trim("Sole", match p.kind { S::Sneakers => "#ffffff", S::Geta => "#a9794c", _ => "#2a211e" });
            let second = self.trim("ShoeTrim", p.color2.as_deref().unwrap_or(match p.kind { S::Sneakers => "#d94a4a", _ => "#2a211e" }));
            // long trousers fall over the boots
            let high = |legs: f32| match p.kind { S::Boots | S::HighBoots if legs > 1.7 => 1.95, S::Boots => 1.62, S::HighBoots => 1.12, S::Sneakers => 1.93, _ => 1.99 };
            let grow = 0.0052 * u;
            for side in 0..2 {
                let m = if side == 0 { Vec3::ONE } else { vec3(-1.0, 1.0, 1.0) };
                let mirror = |sk: Skin| if side == 1 { Skin(sk.0.map(|(b, w)| (other(b), w))) } else { sk };
                let high = high(self.hide.legs);
                let straps = matches!(p.kind, S::Sandals | S::Geta | S::Slippers);
                if !straps {
                    let boot = matches!(p.kind, S::Boots | S::HighBoots) && high < 1.9;
                    let ids = leg(&mut s, mat, high, &|_, t| grow * if high > 1.9 { lerp(0.3, 1.0, smoothstep(1.96, 2.0, t)) } else { 1.0 } + if boot { 0.003 * u + (self.b.leg_radius(1.5)[0] - self.b.leg_radius(t)[0]).max(0.0) * 0.4 } else { 0.0 }, side);
                    let trim = if p.kind == S::Sneakers { second } else { mat };
                    self.hem(&mut s, &ids[0], true, Vec3::Z, 0.0032 * u, 0.02 * u, trim, side == 1);
                    self.b.foot(&mut s, ids.last().unwrap(), side == 1, mat, grow);
                }
                // the sole: outline of the foot, a little larger
                let (h0, h1, big) = match p.kind { S::Sneakers => (0.0, 0.0125, 0.0082), S::Geta => (0.004, 0.016, 0.010), S::Sandals | S::Slippers => (0.0, 0.008, 0.0070), S::Boots | S::HighBoots => (0.0, 0.011, 0.0082), _ => (0.0, 0.0065, 0.0068) };
                let outline = |a: f32, o: f32| {
                    // heel at the back, ball in front
                    let (sn, cs) = a.sin_cos();
                    let long = if cs > 0.0 { 0.1165 } else { 0.0275 };
                    let y = -cs * (long * f + o) + 0.016 * u - 0.0 * f;
                    let t = (-cs * long).clamp(-0.13, 0.03);
                    let w = lerp(0.0215, 0.0250, smoothstep(-0.02, -0.09, t)) * f;
                    let e = 0.80;
                    vec2(self.b.ankle.x + spow(sn, e) * (w + o) - (y - 0.016 * u) * 0.05, y)
                };
                let ff = s.faces.len();
                let n = 28;
                let levels = [(h0, 0.94f32), (h0 + 0.0015, 1.0), (h1 * 0.62, 1.0), (h1, 0.93)];
                let ids: Vec<Vec<u32>> = levels
                    .iter()
                    .map(|(z, k)| {
                        (0..n)
                            .map(|i| {
                                let q = outline(i as f32 / n as f32 * TAU, big * u * k);
                                let toe = smoothstep(self.b.ball.y + 0.01 * u, self.b.ball.y - 0.02 * u, q.y);
                                s.vert(Vert::new(vec3(q.x, q.y, z * u) * m, mirror(Skin::one(b::FOOT).mix(Skin::one(b::TOES), toe))))
                            })
                            .collect()
                    })
                    .collect();
                s.net(&ids, true, sole, |x, v| vec2(x, v));
                s.cap(&ids[0], false, sole, vec2(0.5, 0.0), Vec3::ZERO);
                s.cap(&ids[3], true, sole, vec2(0.5, 1.0), Vec3::ZERO);
                if side == 1 {
                    flip_from(&mut s, ff);
                }
                if p.kind == S::Sneakers {
                    // laces over the instep
                    for i in 0..4 {
                        let y = lerp(-0.034, -0.066, i as f32 / 3.0) * f + 0.016 * u;
                        let zt = lerp(0.0355, 0.0275, i as f32 / 3.0) * f + grow;
                        let pts: Vec<Vec3> = (0..7).map(|j| { let k = j as f32 / 3.0 - 1.0; vec3(self.b.ankle.x + k * 0.0125 * f - (y - 0.016 * u) * 0.05, y - 0.002 * f, zt - k * k * 0.0055 * f) * m }).collect();
                        let path = Path::new(&pts);
                        Tube { path: &path, up: &|_| vec3(0.0, -0.4, 1.0), cols: 5, rows: 6, mat: sole }.add(&mut s, |_| vec2(0.0026, 0.0014) * u, |_| mirror(Skin::one(b::FOOT)));
                    }
                }
                if straps {
                    // two straps from the toes back to the sides
                    for x in [1.0f32, -1.0] {
                        let y = 0.016 * u;
                        let pts = [vec3(self.b.ankle.x + 0.004 * f, y - 0.098 * f, 0.0185 * f), vec3(self.b.ankle.x + (0.003 + 0.010 * x) * f, y - 0.075 * f, 0.0265 * f), vec3(self.b.ankle.x + 0.021 * x * f, y - 0.045 * f, 0.021 * f), vec3(self.b.ankle.x + 0.0235 * x * f, y - 0.022 * f, 0.006 * f)].map(|q| q * m);
                        let path = Path::new(&pts);
                        Tube { path: &path, up: &|v| vec3(0.0, -0.3, 1.0) + vec3(x * v, 0.0, 0.0) * m.x, cols: 8, rows: 14, mat }.add(&mut s, |_| vec2(0.0052, 0.0022) * u, |v| mirror(Skin::one(b::TOES).mix(Skin::one(b::FOOT), smoothstep(0.0, 0.4, v))));
                    }
                }
            }
            if !matches!(p.kind, S::Sandals | S::Geta | S::Slippers) {
                let high = high(self.hide.legs);
                self.hide.legs_low = self.hide.legs_low.min(high + 0.05);
            }
        }
        self.out.push(("Shoes".into(), s));
    }

    /// Tie or bow at the collar.
    fn collar_things(&mut self) {
        let u = self.u();
        let neck = self.b.spine[4].z;
        let red = "#b8323c";
        let mut s = Shape::default();
        for a in self.p.accessories.clone() {
            // a sailor collar ends lower
            let low = if self.p.top.kind == Top::Sailor { lerp(self.b.spine[3].z, neck, 0.04) } else { neck - 0.010 * u };
            let color = a.color.as_deref().unwrap_or(red);
            match a.kind {
                Accessory::NeckTie => {
                    let mat = self.cloth("Tie", color, a.color2.as_deref(), a.print);
                    self.necktie(&mut s, neck - 0.002 * u, mat);
                }
                Accessory::BowTie | Accessory::Ribbon => {
                    let mat = self.cloth("Ribbon", color, a.color2.as_deref(), a.print);
                    let (size, tails) = if a.kind == Accessory::Ribbon { (0.036 * u, 1.35) } else { (0.027 * u, 0.0) };
                    let p = self.on(0.0, low, self.front_of(low) + 0.003 * u);
                    let skin = self.b.skin_at(p);
                    self.bow(&mut s, p, vec3(0.0, -1.0, 0.25), size, tails, mat, skin);
                }
                _ => {}
            }
        }
        if !s.faces.is_empty() {
            self.out.push(("Tie".into(), s));
        }
    }

    /// Everything, from the inside out.
    pub fn dress(&mut self) {
        self.hide = Hide { trunk: [9.0, 0.0], arms: 0.0, legs: -1.0, legs_low: 9.0, hands: false };
        self.bottom();
        self.top();
        self.collar_things();
        self.over();
        self.feet();
        self.accessories();
    }
}
