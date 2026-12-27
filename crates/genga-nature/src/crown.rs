//! The leaves: cards with a picture of a leafy twig, laid around every tuft like tiles that stand up a little.
//! Their light comes from the shape of the whole crown and not from the single card, so the crown reads as soft masses.

use crate::{grow::{Skeleton, spread}, kind::Kind, wood::{Sway, openness}};
use genga_core::*;
use std::f32::consts::TAU;

pub struct Card {
    /// the middle, and half its sides: to the right and up along its twig
    pub at: Vec3,
    pub x: Vec3,
    pub y: Vec3,
    /// how far the middle stands out
    pub cup: Vec3,
    pub cell: usize,
    pub clump: usize,
    pub sway: [f32; 3],
    pub open: f32,
    /// the middle step has this one, larger
    pub keep: bool,
}

pub fn cards(sk: &Skeleton, k: &Kind, sway: &Sway, cells: usize, seed: u64, snow: bool) -> Vec<Card> {
    let mut r = Rng::new(seed.wrapping_mul(31) ^ 0x1EAF);
    let mut out = vec![];
    let h = sk.height;
    for (c, b) in sk.clumps.iter().enumerate() {
        // the wood of this tuft: where a card may hang on
        let wood: Vec<(usize, f32, Vec3)> = sk.limbs.iter().enumerate().filter(|(_, l)| l.clump == Some(c)).flat_map(|(i, l)| {
            let from = if l.level == crate::grow::TWIG { 0.2 } else { 0.62 };
            (0..9).map(move |j| { let s = l.length() * lerp(from, 1.0, j as f32 / 8.0); (i, s, l.point(s)) })
        }).collect();
        let outward = (b.center - sk.crown).normalize_or(Vec3::Z);
        let n = if b.inner { k.cards * 2 / 3 } else { k.cards };
        let mut kept = 0.0;
        for (i, d) in spread(n, -0.92, r.range(0.0, TAU)).into_iter().enumerate() {
            // the pole of the spread looks out of the crown: most leaves are where the light is
            let d = Quat::from_rotation_arc(Vec3::Z, (outward + Vec3::Z * 0.45).normalize_or(Vec3::Z)) * d;
            let d = (d + r.unit_vec3() * 0.22).normalize();
            // every other card stands out of the tuft: from the side it shows its leaves and not its edge
            let stands = i % 2 == 1;
            let deep = if i % 7 == 3 { r.range(0.3, 0.5) } else if stands { r.range(0.6, 0.8) } else { r.range(0.74, 0.96) };
            // what hangs below its tuft has no twig to hang on
            let deep = deep * (1.0 - 0.28 * smoothstep(-0.2, -0.8, d.z));
            let p = b.center + d * b.radii * deep;
            // nobody sees the ones in the middle of a neighbour
            if sk.clumps.iter().enumerate().any(|(o, q)| o != c && ((p - q.center) / q.radii).length() < 0.5) && r.f32() < 0.8 { continue }
            let size = k.card * h * r.range(0.84, 1.18);
            let face = (d / b.radii.normalize() * 0.6 + outward * 0.35 + Vec3::Z * 0.25).normalize_or(Vec3::Z);
            // it grows away from the wood, more along the tuft than out of it
            let near = |q: Vec3| *wood.iter().min_by(|a, b| a.2.distance_squared(q).total_cmp(&b.2.distance_squared(q))).unwrap();
            let away = (p - near(p).2).normalize_or(d);
            let out_of = if stands { 0.75 + 0.25 * k.outward } else { k.outward };
            let way = away.lerp(d, 0.5);
            let mut y = (way - face * way.dot(face) * (1.0 - out_of) + r.unit_vec3() * 0.3 - Vec3::Z * k.droop).normalize_or(away);
            if y.cross(face).length() < 0.2 { y = (y + face.any_orthonormal_vector() * 0.3).normalize() }
            let mut z = (face - y * face.dot(y)).normalize();
            z = Quat::from_axis_angle(y, if stands { r.range(-1.5, 1.5) } else { r.range(-0.6, 0.6) }) * z;
            let x = y.cross(z);
            // its twig comes out of the wood: no card hangs in the air
            let foot = p - y * size * 0.47;
            let (limb, s, stem) = near(foot);
            let at = stem + (foot - stem).clamp_length_max(size * 0.1) + y * size * 0.47;
            kept += k.middle;
            let keep = kept >= 1.0;
            if keep { kept -= 1.0 }
            let mut w = sway.at(sk, limb, s, at.z);
            w[1] = (w[1] + r.range(-0.03, 0.03)).rem_euclid(1.0);
            let open = (openness(sk, p) * (0.55 + 0.45 * smoothstep(0.35, 0.95, deep)) * (0.6 + 0.4 * smoothstep(-0.75, 0.45, d.z)) * r.range(0.7, 1.05)).clamp(0.05, 0.98);
            out.push(Card { at, x: x * size / 2.0, y: y * size / 2.0, cup: z * size * k.cup * r.range(0.7, 1.3), cell: { let c = r.index(cells); if snow { c % (cells / 2) + if z.z > 0.2 { cells / 2 } else { 0 } } else { c } }, clump: c, sway: w, open, keep });
        }
    }
    // small twigs along the branches: they join one tuft to the next
    let mut kept = 0.0;
    for (i, l) in sk.limbs.iter().enumerate().filter(|(_, l)| l.level > 0 && l.level != crate::grow::TWIG) {
        let Some(c) = l.clump else { continue };
        for j in 0..k.between {
            let s = l.length() * lerp(0.42, 0.9, (j as f32 + r.f32()) / k.between as f32);
            let (stem, way) = (l.point(s), l.direction(s));
            let side = Quat::from_axis_angle(way, r.range(0.0, TAU)) * way.any_orthonormal_vector();
            let side = (side + Vec3::Z * 0.3).normalize_or(Vec3::Z);
            let y = (way * 0.5 + side * 0.85 - Vec3::Z * k.droop * 0.5).normalize_or(way);
            let z = Quat::from_axis_angle(y, r.range(-1.2, 1.2)) * (Vec3::Z - y * y.z).normalize_or(side.any_orthonormal_vector());
            let size = k.card * h * r.range(0.72, 1.0);
            let at = stem + y * size * 0.47;
            kept += k.middle;
            let keep = kept >= 1.0;
            if keep { kept -= 1.0 }
            let cell = { let c = r.index(cells); if snow { c % (cells / 2) + if z.z > 0.2 { cells / 2 } else { 0 } } else { c } };
            out.push(Card { at, x: y.cross(z) * size / 2.0, y: y * size / 2.0, cup: z * size * k.cup, cell, clump: c, sway: sway.at(sk, i, s, at.z), open: (openness(sk, at) * r.range(0.7, 1.0)).clamp(0.05, 0.98), keep });
        }
    }
    out
}
/// The way the crown faces at a point: out of its tuft, out of the crown, a little to the sky.
pub fn facing(sk: &Skeleton, clump: usize, p: Vec3) -> Vec3 {
    let b = &sk.clumps[clump];
    let own = p - b.center;
    // between two tufts only the crown counts
    let tuft = (own / (b.radii * b.radii)).normalize_or(Vec3::Z) * smoothstep(2.2, 1.2, (own / b.radii).length());
    let crown = ((p - sk.crown) / (sk.crown_radii * sk.crown_radii)).normalize_or(Vec3::Z);
    let n = (tuft * 0.75 + crown * 0.55 + Vec3::Z * 0.35).normalize_or(Vec3::Z);
    // light comes back from the ground: nothing faces it fully
    vec3(n.x, n.y, n.z.max(-0.25)).normalize_or(Vec3::Z)
}
