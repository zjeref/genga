//! Long leaves: a strip of the picture that bends along a line. Palm leaves, fern, sprays of a spruce, hanging twigs, blades of grass.

use crate::{kind::Kind, grow::Skeleton, tree::{Part, cell}, wood::Sway};
use genga_core::*;
use std::f32::consts::TAU;

/// One strip from its foot to its tip.
pub struct Strip {
    pub spine: Vec<Vec3>,
    /// half its width, to the right
    pub side: Vec<Vec3>,
    pub normal: Vec<Vec3>,
    /// how far the middle stands above the sides, for the width: 0 = flat
    pub fold: f32,
    pub cell: usize,
    pub color: Vec<[f32; 4]>,
    /// the middle step has it too
    pub keep: bool,
}
/// How a strip grows: it leaves at `rise` radians above the ground and gives way by `droop` radians until its tip.
pub struct Way {
    pub foot: Vec3,
    /// around the plant
    pub turn: f32,
    pub rise: f32,
    pub droop: f32,
    /// 2 = it gives way more and more towards its tip, 1 = evenly from its foot on
    pub late: f32,
    pub length: f32,
    pub pieces: usize,
}
impl Way {
    /// The line, and the way it runs at each point.
    pub fn line(&self) -> (Vec<Vec3>, Vec<Vec3>) {
        let out = Vec2::from_angle(self.turn).extend(0.0);
        let step = self.length / self.pieces as f32;
        let along = |t: f32| { let a = (self.rise - self.droop * t.powf(self.late)).max(-1.52); out * a.cos() + Vec3::Z * a.sin() };
        let mut at = self.foot;
        let mut spine = vec![at];
        for i in 0..self.pieces { at += along((i as f32 + 0.5) / self.pieces as f32) * step; spine.push(at) }
        (spine, (0..=self.pieces).map(|i| along(i as f32 / self.pieces as f32)).collect())
    }
}
impl Strip {
    /// `roll` turns it around its own line; `sway` at its foot; `whole` = height of the plant.
    pub fn along(w: &Way, half: f32, roll: f32, fold: f32, cell: usize, sway: [f32; 3], whole: f32, open: f32) -> Strip {
        let (spine, way) = w.line();
        let flat = vec3(-w.turn.sin(), w.turn.cos(), 0.0) * -1.0;
        let n = spine.len();
        let side: Vec<Vec3> = way.iter().map(|d| Quat::from_axis_angle(*d, roll) * flat * half).collect();
        let normal: Vec<Vec3> = way.iter().zip(&side).map(|(d, s)| { let n = s.cross(*d).normalize_or(Vec3::Z); (if n.z < 0.0 { -n } else { n } + Vec3::Z * 0.6).normalize() }).collect();
        let color = (0..n).map(|i| {
            let t = i as f32 / (n - 1) as f32;
            [(spine[i].z / whole).clamp(0.0, 1.0).powf(1.7), sway[1], (sway[2] + (1.0 - sway[2]) * t * t * 0.9).min(1.0), (open * lerp(0.6, 1.0, (t * 2.0).min(1.0))).min(0.98)]
        }).collect();
        Strip { spine, side, normal, fold, cell, color, keep: true }
    }
}

/// Near: every piece, folded. Middle: half the pieces, flat, only the strips that are kept, wider.
pub fn add<'a>(p: &mut Part, strips: impl Iterator<Item = &'a Strip>, near: bool, wider: f32) -> Vec<[u32; 3]> {
    let mut out = vec![];
    for s in strips {
        let n = s.spine.len();
        let rows: Vec<usize> = if near { (0..n).collect() } else { (0..n).filter(|i| i % 2 == 0 || *i == n - 1).collect() };
        let folded = near && s.fold != 0.0;
        let wide = if folded { 3 } else { 2 };
        let base = p.points.len() as u32;
        let at = cell(s.cell);
        for &i in &rows {
            let y = i as f32 / (n - 1) as f32;
            let up = s.side[i].cross(s.spine[(i + 1).min(n - 1)] - s.spine[i.saturating_sub(1).min(n - 2)]).normalize_or(Vec3::Z) * s.side[i].length() * s.fold;
            for x in if folded { &[-1.0f32, 0.0, 1.0][..] } else { &[-1.0f32, 1.0] } {
                p.points.push(s.spine[i] + s.side[i] * *x * wider + if *x == 0.0 { up } else if folded { up * -0.5 } else { Vec3::ZERO });
                // both halves of a fold look a little to their own side
                p.normals.push((s.normal[i] + if folded { s.side[i].normalize_or(Vec3::X) * *x * s.fold * 0.9 } else { Vec3::ZERO }).normalize_or(Vec3::Z));
                p.uvs.push(at.0 + vec2(x * 0.5 + 0.5, y) * at.1);
                p.colors.push(s.color[i]);
            }
        }
        for r in 0..rows.len() as u32 - 1 {
            for q in 0..wide - 1 {
                let a = base + r * wide + q;
                let (b, c, d) = (a + 1, a + wide + 1, a + wide);
                out.extend([[a, b, c], [a, c, d]]);
            }
        }
    }
    out
}

/// The leaves of a palm: the young ones stand, the old ones hang.
pub fn palm(sk: &Skeleton, k: &Kind, cells: usize, seed: u64) -> Vec<Strip> {
    let mut r = Rng::new(seed ^ 0x9A17);
    let trunk = &sk.limbs[0];
    let top = trunk.point(trunk.length());
    let h = sk.height;
    let mut kept = 0.0;
    (0..k.clumps).map(|i| {
        let t = (i as f32 + 0.5) / k.clumps as f32;
        let turn = i as f32 * 2.399_963 + r.range(-0.2, 0.2);
        let w = Way { foot: top + Vec2::from_angle(turn).extend(0.0) * trunk.radius(trunk.length()) * 0.5 - Vec3::Z * t * 0.02 * h, turn, rise: lerp(1.25, -0.25, t.powf(0.8)) + r.range(-0.1, 0.1), droop: k.droop * lerp(0.9, 1.5, t) * r.range(0.85, 1.15), late: 2.0, length: k.wide * h * lerp(0.82, 1.0, (t * 2.5).min(1.0)) * r.range(0.92, 1.08), pieces: 6 };
        let mut s = Strip::along(&w, k.card * h, r.range(-0.25, 0.25), k.cup, r.index(cells), [0.8, r.f32(), 0.12], h * k.crown[1], lerp(1.0, 0.75, t));
        kept += k.middle;
        s.keep = kept >= 1.0;
        if s.keep { kept -= 1.0 }
        s
    }).collect()
}
/// Long twigs that hang from every tuft down towards the ground.
pub fn hanging(sk: &Skeleton, k: &Kind, sway: &Sway, cells: usize, seed: u64) -> Vec<Strip> {
    let mut r = Rng::new(seed ^ 0x3A19);
    let (count, long) = k.strands;
    let h = sk.height;
    let mut kept = 0.0;
    let mut out = vec![];
    for (c, b) in sk.clumps.iter().enumerate().filter(|(_, b)| !b.inner) {
        let Some(limb) = sk.limbs.iter().position(|l| l.clump == Some(c)) else { continue };
        let first = r.range(0.0, TAU);
        for i in 0..count {
            let turn = first + i as f32 * 2.399_963;
            let far = ((i as f32 + 0.6) / count as f32).sqrt();
            let foot = b.center + vec3(turn.cos(), turn.sin(), 0.0) * b.radii * far * 0.92 + Vec3::Z * b.radii.z * (0.75 * (1.0 - far * far).max(0.0).sqrt() - 0.05);
            // it hangs outwards of its own tuft, and nobody has to duck
            let length = (long * h * r.range(0.3, 1.1)).min((foot.z - 0.1 * h) * r.range(0.6, 1.0));
            if length < 0.08 * h { continue }
            let at = sway.at(sk, limb, sk.limbs[limb].length(), foot.z);
            let w = Way { foot, turn, rise: r.range(-0.3, 0.3), droop: 4.0, late: 0.72, length: length * 1.12, pieces: 5 };
            let mut s = Strip::along(&w, k.card * h * 0.5 * r.range(0.85, 1.15), r.range(-0.9, 0.9), 0.0, r.index(cells), [at[0], (at[1] + r.range(-0.05, 0.05)).rem_euclid(1.0), at[2]], h, 0.9);
            // straight down it has no side of its own: any way around is right
            let spin = Quat::from_rotation_z(r.range(-1.2, 1.2));
            s.side.iter_mut().for_each(|v| *v = spin * *v);
            let away = ((foot - sk.crown) * vec3(1.0, 1.0, 0.4)).normalize_or(Vec3::Z);
            s.normal.iter_mut().for_each(|n| *n = (away + Vec3::Z * 0.45).normalize());
            kept += k.middle;
            s.keep = kept >= 1.0;
            if s.keep { kept -= 1.0 }
            out.push(s);
        }
    }
    out
}
/// The branches of a spruce: a long spray along each, two more that leave it to the sides.
pub fn sprays(sk: &Skeleton, k: &Kind, sway: &Sway, cells: usize, seed: u64) -> Vec<Strip> {
    let mut r = Rng::new(seed ^ 0x51A7);
    let h = sk.height;
    let mut out = vec![];
    let trunk = &sk.limbs[0];
    let mut kept = 0.0;
    for (i, b) in sk.sprays.iter().enumerate() {
        let len = b.length();
        let at = sway.at(sk, 0, b.at, b.points[0].z);
        let swing = (len / h * 1.3).min(1.0);
        let phase = b.phase;
        let flat = |d: Vec3| d.truncate().normalize_or(Vec2::X);
        let go = flat(b.points[b.points.len() - 1] - b.points[0]);
        let turn = go.y.atan2(go.x);
        // like the branch itself: a little down, then up again at the end
        let pieces = 4;
        let spine: Vec<Vec3> = (0..=pieces).map(|j| b.point(len * j as f32 / pieces as f32)).collect();
        let half = k.card * h * (len / (k.wide * h)).clamp(0.3, 1.1).powf(0.7);
        // each one a little tilted: nobody sees a whole row from its edge
        let right = Quat::from_axis_angle((b.points[b.points.len() - 1] - b.points[0]).normalize_or(Vec3::X), r.range(-0.5, 0.5)) * vec3(go.y, -go.x, 0.0);
        let color = |t: f32, z: f32| [(z / h).clamp(0.0, 1.0).powf(1.7), phase, (swing * t * t).min(1.0), crate::wood::openness(sk, trunk.point(b.at).lerp(b.point(len * t), 0.9)).min(0.98)];
        // out of the cone and to the sky
        let face = |p: Vec3| { let a = trunk.point(b.at); let d = (p - a).truncate().normalize_or(go); vec3(d.x, d.y, 0.4).normalize() };
        kept += k.middle;
        let keep = kept >= 1.0;
        if keep { kept -= 1.0 }
        out.push(Strip { side: vec![right * half; pieces + 1], normal: spine.iter().map(|p| face(*p)).collect(), fold: k.cup * 1.6, cell: r.index(cells), color: (0..=pieces).map(|j| color(j as f32 / pieces as f32, spine[j].z)).collect(), spine, keep });
        for s in [-1.0f32, 1.0] {
            let t = r.range(0.24, 0.42);
            let foot = b.point(len * t);
            let w = Way { foot, turn: turn + s * r.range(0.6, 0.85), rise: r.range(-0.35, -0.05), droop: k.droop * 0.8, late: 2.0, length: len * (1.0 - t) * r.range(0.72, 0.9), pieces: 2 };
            let mut l = Strip::along(&w, half * 0.72, s * r.range(0.3, 0.7), 0.0, r.index(cells), at, h, 0.9);
            l.normal = l.spine.iter().map(|p| face(*p)).collect();
            l.color = l.spine.iter().enumerate().map(|(j, p)| color(lerp(t, 1.0, j as f32 / 2.0), p.z)).collect();
            l.keep = keep && i % 2 == 0;
            out.push(l);
        }
    }
    // the leader at the very top
    let top = trunk.point(trunk.length());
    for i in 0..3 {
        let turn = i as f32 * TAU / 6.0;
        let w = Way { foot: top - Vec3::Z * 0.075 * h, turn, rise: 1.5, droop: 0.0, late: 2.0, length: 0.095 * h, pieces: 1 };
        let mut l = Strip::along(&w, 0.022 * h, 0.0, 0.0, r.index(cells), [0.9, 0.5, 0.2], h, 1.0);
        l.normal = vec![Vec3::Z; 2];
        out.push(l);
    }
    out
}
