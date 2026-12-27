//! Where the joints of a body are: seen from many sides, brought together in space.

use crate::{views::*, *};
use genga_core::*;
use genga_geo::{bvh::MeshBvh, cells::Solid};
use rayon::prelude::*;

/// A place in space that several cameras agree on.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub at: Vec3,
    /// 0..1
    pub sure: f32,
}
/// One camera saw a point here.
#[derive(Clone, Copy)]
pub struct Sight<'a> {
    pub eye: &'a Eye,
    pub at: Vec2,
    pub score: f32,
}

/// The place where lines of sight meet. Wrong ones are left out. `near`: how many pixels of
/// disagreement are normal.
pub fn meet(sights: &[Sight], near: f32) -> Option<Spot> {
    let s: Vec<&Sight> = sights.iter().filter(|s| s.score > 0.05 && s.at.is_finite()).collect();
    let rays: Vec<(Vec3, Vec3)> = s.iter().map(|s| s.eye.ray(s.at)).collect();
    let total: f32 = s.iter().map(|s| s.score).sum();
    let agree = |p: Vec3| -> f32 {
        s.iter().map(|s| {
            let q = s.eye.see(p);
            let e = q.truncate().distance(s.at) / near;
            if q.z > 0.0 { s.score / (1.0 + e * e) } else { 0.0 }
        }).sum()
    };
    // the pair of lines that most others agree with
    let mut best: Option<(f32, Vec3)> = None;
    for i in 0..s.len() {
        for j in i + 1..s.len() {
            let ((a, u), (b, v)) = (rays[i], rays[j]);
            let c = u.dot(v);
            // nearly the same direction says nothing about the distance
            if c.abs() > 0.985 {
                continue;
            }
            let d = b - a;
            let t = (d.dot(u) - c * d.dot(v)) / (1.0 - c * c);
            let r = (c * d.dot(u) - d.dot(v)) / (1.0 - c * c);
            let p = (a + u * t + b + v * r) / 2.0;
            let k = agree(p);
            if best.is_none_or(|b| k > b.0) {
                best = Some((k, p));
            }
        }
    }
    let mut p = best?.1;
    for _ in 0..8 {
        // nearest to all lines, each weighted by how well it fits
        let (mut m, mut r) = (Mat3::ZERO, Vec3::ZERO);
        for (s, (a, u)) in s.iter().zip(&rays) {
            let q = s.eye.see(p);
            let e = q.truncate().distance(s.at) / near;
            let px = if s.eye.flat { s.eye.focal } else { s.eye.focal / q.z.max(1e-6) };
            let w = s.score / (1.0 + e * e).powi(2) * px * px;
            let side = Mat3::IDENTITY - Mat3::from_cols(*u * u.x, *u * u.y, *u * u.z);
            m += side * w;
            r += side * *a * w;
        }
        if m.determinant().abs() < 1e-20 {
            break;
        }
        p = m.inverse() * r;
    }
    p.is_finite().then(|| Spot { at: p, sure: (agree(p) / total.max(1e-6)).clamp(0.0, 1.0) * (total / s.len() as f32 * 1.4).min(1.0) })
}

/// Number of the same point on the other side of the body.
pub fn mirrored(i: usize) -> usize {
    match i {
        0 => 0,
        1..=16 => if i % 2 == 1 { i + 1 } else { i - 1 },
        17..=19 => i + 3,
        20..=22 => i - 3,
        91..=111 => i + 21,
        112..=132 => i - 21,
        _ => {
            let f = i - at::FACE;
            at::FACE + match f {
                0..=16 => 16 - f,
                17..=26 => 43 - f,
                27..=30 => f,
                31..=35 => 66 - f,
                36..=39 | 42..=45 => 81 - f,
                40 | 41 | 46 | 47 => 87 - f,
                48..=54 => 102 - f,
                55..=59 => 114 - f,
                60..=64 => 124 - f,
                _ => 132 - f,
            }
        }
    }
}

/// What was found.
#[derive(Clone, Debug)]
pub struct Joints {
    /// the 133 points in the space of the body
    pub at: Vec<Option<Spot>>,
    /// 106 points of the face, when the network for faces recognised one
    pub face: Option<Vec<Vec3>>,
    /// where the character looks, level
    pub front: Vec3,
    /// how sure the body as a whole is, 0..1
    pub sure: f32,
    /// left and right were nearly the same and were made equal
    pub symmetric: bool,
    /// a point on the plane that cuts the mesh into two halves that are mirror images, if there is one
    pub halves: Option<Vec3>,
}
impl Joints {
    pub fn get(&self, i: usize) -> Option<Vec3> {
        self.at[i].map(|s| s.at)
    }
    /// Middle of some points, those that were found.
    pub fn middle(&self, of: &[usize]) -> Option<Vec3> {
        let v: Vec<Vec3> = of.iter().filter_map(|i| self.get(*i)).collect();
        (!v.is_empty()).then(|| v.iter().sum::<Vec3>() / v.len() as f32)
    }
    pub fn left(&self) -> Vec3 {
        // front is -Y for a character whose left is +X
        Vec3::Z.cross(self.front).normalize()
    }
}

const VIEWS: usize = 12;
const GREY: [u8; 3] = [128; 3];

/// Look at the body from all around and find its joints. `progress` 0..1.
pub fn find(b: &Body, people: &People, progress: &mut dyn FnMut(f32) -> Result<()>) -> Result<Joints> {
    let (center, radius) = (b.bounds.center(), b.bounds.radius());
    if b.tri_count() == 0 || !(radius > 1e-6 && radius.is_finite()) {
        return Err(Error::invalid("there is no surface to look at"));
    }
    let size = glam::uvec2(576, 768);
    let mut eyes = vec![];
    let mut marks: Vec<Marks> = vec![];
    for i in 0..VIEWS {
        progress(i as f32 / VIEWS as f32 * 0.7)?;
        let t = i as f32 / VIEWS as f32 * std::f32::consts::TAU;
        let eye = Eye::around(center, vec3(t.sin(), -t.cos(), if i % 2 == 0 { 0.08 } else { 0.32 }), radius, size, 0.4);
        let v = draw(b, &eye, GREY);
        let Some(rect) = v.filled() else { continue };
        let m = people.look(&v.picture, &rect)?;
        // the same in the mirror
        let w = size.x as f32;
        let flat = image::imageops::flip_horizontal(&v.picture);
        let n = people.look(&flat, &Rect { min: vec2(w - rect.max.x, rect.min.y), max: vec2(w - rect.min.x, rect.max.y) })?;
        let n = Marks { at: (0..POINTS).map(|i| n.at[mirrored(i)]).map(|p| vec2(w - p.x, p.y)).collect(), score: (0..POINTS).map(|i| n.score[mirrored(i)]).collect() };
        eyes.extend([eye, eye]);
        marks.extend([m, n]);
    }
    let near = 0.012 * eyes.first().map_or(1.0, |e| 2.0 * radius * e.focal / e.see(center).z);
    let solve = |marks: &[Marks], swapped: &[bool]| -> Vec<Option<Spot>> {
        (0..POINTS).into_par_iter().map(|i| {
            let s: Vec<Sight> = eyes.iter().zip(marks).zip(swapped).map(|((eye, m), sw)| {
                let k = if *sw { mirrored(i) } else { i };
                Sight { eye, at: m.at[k], score: m.score[k] }
            }).collect();
            meet(&s, near)
        }).collect()
    };
    let mut swapped = vec![false; marks.len()];
    let mut at = solve(&marks, &swapped);
    // from behind, left and right are easily mistaken: does a picture fit better the other way round?
    for _ in 0..3 {
        let misfit = |k: usize, sw: bool| -> f32 {
            (5..23).filter_map(|i| {
                let j = if sw { mirrored(i) } else { i };
                let e = eyes[k].see(at[i]?.at).truncate().distance(marks[k].at[j]) / near;
                Some(marks[k].score[j] * (e * e / (4.0 + e * e)))
            }).sum()
        };
        let new: Vec<bool> = (0..marks.len()).map(|k| misfit(k, true) < misfit(k, false) * 0.8).collect();
        if new == swapped {
            break;
        }
        swapped = new;
        at = solve(&marks, &swapped);
    }
    let sure = (5..17).map(|i| at[i].map_or(0.0, |s| s.sure)).sum::<f32>() / 12.0;
    let get = |i: usize| at[i].map(|s| s.at);
    let side = |pair: [usize; 2]| Some(get(pair[0])? - get(pair[1])?);
    let left = [side(at::HIP), side(at::SHOULDER), side(at::KNEE)].into_iter().flatten().sum::<Vec3>().with_z(0.0);
    let front = (-Vec3::Z.cross(left)).try_normalize().unwrap_or(Vec3::NEG_Y);
    // straight ahead when it nearly is
    let turn = front.x.atan2(-front.y);
    let quarter = std::f32::consts::FRAC_PI_2;
    let snapped = (turn / quarter).round() * quarter;
    let mut front = if (turn - snapped).abs() < 0.2 { vec3(snapped.sin(), -snapped.cos(), 0.0) } else { front };
    // the shape knows better than the pictures where the middle is
    let halves = halves(b);
    if let Some((_, n)) = halves {
        let f = Vec3::Z.cross(n);
        let f = if f.dot(front) < 0.0 { -f } else { f };
        if f.dot(front) > 0.7 { front = f }
    }
    let mut j = Joints { at, face: None, front, sure, symmetric: false, halves: halves.filter(|h| h.1.dot(front).abs() < 0.01).map(|h| h.0) };
    if sure < 0.2 {
        return Ok(j);
    }
    progress(0.72)?;
    hands(b, people, &mut j, progress)?;
    progress(0.95)?;
    face(b, people, &mut j)?;
    Ok(j)
}

/// The hands again, close up and from all around the wrist.
fn hands(b: &Body, people: &People, j: &mut Joints, progress: &mut dyn FnMut(f32) -> Result<()>) -> Result<()> {
    for s in 0..2 {
        progress(0.72 + 0.12 * s as f32)?;
        let (Some(w), Some(e)) = (j.get(at::WRIST[s]), j.get(at::ELBOW[s])) else { continue };
        let along = (w - e).normalize_or(Vec3::NEG_Z);
        // how far the hand reaches beyond the wrist, from the first look
        let reach = (1..21).filter_map(|i| j.at[at::HAND[s] + i]).filter(|p| p.sure > 0.2).map(|p| (p.at - w).dot(along)).fold(0.0, f32::max);
        let arm = w.distance(e);
        let reach = if reach > arm * 0.25 { reach.min(arm * 1.2) } else { arm * 0.7 };
        let (center, radius) = (w + along * reach * 0.5, reach * 0.85);
        let up = Quat::from_rotation_arc(Vec3::Z, along);
        let size = glam::uvec2(320, 320);
        let mut seen: Vec<(Eye, Marks)> = vec![];
        for i in 0..10 {
            let t = i as f32 / 10.0 * std::f32::consts::TAU;
            // the hand points up in the picture
            let from = up * vec3(t.sin(), -t.cos(), 0.0);
            let far = radius / 0.2f32.sin();
            let back = -from;
            let turn = Quat::from_mat3(&Mat3::from_cols(back.cross(along).normalize(), along, -back));
            let eye = Eye { view: Affine3A::from_rotation_translation(turn, center + from * far).inverse(), focal: 160.0 / 0.2f32.tan(), flat: false, size };
            let v = draw(b, &eye, GREY);
            let m = people.hand(&v.picture, &Rect { min: vec2(24.0, 24.0), max: vec2(296.0, 296.0) }, 0.0)?;
            seen.push((eye, m));
        }
        let near = 5.0;
        let new: Vec<Option<Spot>> = (0..21).map(|i| meet(&seen.iter().map(|(eye, m)| Sight { eye, at: m.at[i], score: m.score[i] * 1.6 }).collect::<Vec<_>>(), near)).collect();
        let sure = |v: &[Option<Spot>]| v.iter().map(|s| s.map_or(0.0, |s| s.sure)).sum::<f32>() / 21.0;
        let old = &j.at[at::HAND[s]..at::HAND[s] + 21];
        if sure(&new) > sure(old) * 0.7 {
            j.at[at::HAND[s]..at::HAND[s] + 21].clone_from_slice(&new);
        }
    }
    Ok(())
}

/// A camera in front of the head and the size of its picture.
pub(crate) fn face_eye(j: &Joints, turn: f32) -> Option<(Eye, Rect)> {
    let head = j.middle(&[at::EAR[0], at::EAR[1], at::EYE[0], at::EYE[1], at::NOSE])?;
    let pts: Vec<Vec3> = (at::FACE..at::FACE + 68).filter_map(|i| j.at[i]).filter(|s| s.sure > 0.15).map(|s| s.at).collect();
    if pts.len() < 20 {
        return None;
    }
    let b = Aabb::from_points(&pts);
    let r = (b.size().max_element() / 2.0).clamp(1e-4, 1e4);
    let from = Quat::from_rotation_z(turn) * j.front;
    let eye = Eye::around(b.center().lerp(head, 0.3), from, r * 1.9, glam::uvec2(512, 512), 0.35);
    let rect = Rect::around(pts.iter().map(|p| eye.see(*p).truncate()));
    Some((eye, rect))
}

/// The face again, close up.
fn face(b: &Body, people: &People, j: &mut Joints) -> Result<()> {
    let mut seen: Vec<(Eye, Marks)> = vec![];
    for turn in [0.0, 0.35, -0.35, 0.6, -0.6] {
        let Some((eye, rect)) = face_eye(j, turn) else { return Ok(()) };
        let v = draw(b, &eye, GREY);
        let m = people.face(&v.picture, &rect, 0.0)?;
        if turn == 0.0 && m.mean_score(0..106) < 0.4 {
            return Ok(());
        }
        seen.push((eye, m));
    }
    let new: Vec<Option<Spot>> = (0..106).map(|i| meet(&seen.iter().map(|(eye, m)| Sight { eye, at: m.at[i], score: m.score[i] }).collect::<Vec<_>>(), 8.0)).collect();
    if new.iter().flatten().count() == 106 {
        j.face = Some(new.into_iter().flatten().map(|s| s.at).collect());
    }
    Ok(())
}

// ---------------------------------------------------------------- into the body

/// All parts of a body as one mesh, to cast rays at.
pub fn surface(b: &Body) -> (Mesh, MeshBvh) {
    let mut m = Mesh::default();
    let (mut at, mut faces) = (vec![], vec![]);
    for p in &b.parts {
        let n = at.len() as u32;
        at.extend_from_slice(&p.at);
        faces.extend(p.tris.iter().map(|t| t.map(|i| i + n)));
    }
    if let Ok(x) = Mesh::from_polygons(at, &faces, &[]) {
        m = x;
    }
    let bvh = MeshBvh::new(&m);
    (m, bvh)
}

/// The middle of the limb around `p`, in the plane across `along`; `None` when the way out is
/// farther than `most` on several sides (the point is not inside of anything narrow).
pub(crate) fn middle_of(bvh: &MeshBvh, mut p: Vec3, along: Vec3, most: f32) -> Option<(Vec3, f32)> {
    let along = along.normalize_or(Vec3::Z);
    let (u, v) = along.any_orthonormal_pair();
    const N: usize = 16;
    let mut r = 0.0;
    // each step halves the way to the middle
    for _ in 0..4 {
        let mut out: Vec<Vec3> = vec![];
        for i in 0..N {
            let (s, c) = (i as f32 / N as f32 * std::f32::consts::TAU).sin_cos();
            let d = u * c + v * s;
            // from inside the surface looks away from us
            if let Some(h) = bvh.ray(p, d, most).filter(|h| h.normal.dot(d) > 0.0) {
                out.push(p + d * h.distance);
            }
        }
        if out.len() < N * 3 / 4 {
            return None;
        }
        p = out.iter().sum::<Vec3>() / out.len() as f32;
        r = out.iter().map(|q| q.distance(p)).sum::<f32>() / out.len() as f32;
    }
    Some((p, r))
}

/// Make the joints fit the body: into the middle of arms and legs, the same length left and right, and bent the way a
/// body can bend. Says which joints of arms and legs moved, and how far.
pub fn settle(j: &mut Joints, b: &Body, height: f32) -> Vec<(usize, f32)> {
    let old = j.at.clone();
    even(j, height);
    let shapes: Vec<(&[Vec3], &[[u32; 3]])> = b.parts.iter().map(|p| (&p.at[..], &p.tris[..])).collect();
    let solid = Solid::new(&shapes, 128.0);
    let depth = solid.depth();
    let limbs = [[at::SHOULDER[0], at::ELBOW[0], at::WRIST[0]], [at::SHOULDER[1], at::ELBOW[1], at::WRIST[1]], [at::HIP[0], at::KNEE[0], at::ANKLE[0]], [at::HIP[1], at::KNEE[1], at::ANKLE[1]]];
    for _ in 0..3 {
        // what is nearer to another arm or leg is not part of this one
        let lines: Vec<Option<[Vec3; 3]>> = limbs.iter().map(|l| Some([j.get(l[0])?, j.get(l[1])?, j.get(l[2])?])).collect();
        let far = |q: Vec3, l: &[Vec3; 3]| l.windows(2).map(|w| { let d = w[1] - w[0]; q.distance(w[0] + d * ((q - w[0]).dot(d) / d.length_squared().max(1e-12)).clamp(0.0, 1.0)) }).fold(f32::MAX, f32::min);
        for (k, l) in limbs.iter().enumerate() {
            let Some([a, m, e]) = lines[k] else { continue };
            let own = |q: Vec3| { let mine = far(q, &[a, m, e]); lines.iter().enumerate().all(|(i, o)| i == k || o.is_none_or(|o| far(q, &o) >= mine)) };
            let long = a.distance(e).max(1e-5);
            // half way between the guess and the straight line: a guess may lie at the back of the leg
            let straight = a + (e - a) * ((m - a).dot(e - a) / (long * long)).clamp(0.0, 1.0);
            // under a robe or a long coat there may be no leg to be found: cloth is a thin shell that goes on to both sides
            let leg = |c: Vec3, r: f32, along: Vec3| k < 2 || r > 3.0 * solid.step || {
                let (u, r) = (along.normalize_or_zero(), r.max(solid.step));
                let n = solid.cells.iter().filter(|q| { let o = solid.middle(**q as usize) - c; o.dot(u).abs() < 0.5 * solid.step && o.length() < 3.0 * r + solid.step }).count();
                n as f32 * solid.step * solid.step < 2.2 * std::f32::consts::PI * r * r
            };
            let mut to = |i: usize, p: Vec3, along: Vec3, line: Vec3| if let (Some((c, r)), Some(k)) = (solid.limb(&depth, p, along, line, 0.22 * long, own), j.at[i].as_mut()) && leg(c, r, along) { k.at = p.lerp(c, 0.85) };
            to(l[1], m, e - a, m.lerp(straight, 0.5));
            to(l[2], e, e - m, e);
            // the hip stands above the middle of the thigh, not at the belly
            if k > 1 {
                let p = a.lerp(m, 0.3);
                if let (Some((c, r)), Some(h)) = (solid.limb(&depth, p, m - a, p, 0.25 * long, own), j.at[l[0]].as_mut()) && leg(c, r, m - a) {
                    h.at += j.front * (c - p).dot(j.front).clamp(-0.05 * height, 0.05 * height) * 0.8;
                }
            }
        }
        if j.symmetric { even(j, height); }
    }
    // inverse kinematics must know which way to bend: knees to the front, elbows to the back
    for (k, l) in limbs.iter().enumerate() {
        let (Some(a), Some(mut m), Some(e)) = (j.get(l[0]), j.get(l[1]), j.get(l[2])) else { continue };
        if k > 1 {
            m = straightened(a, m, e, j.front);
        } else if let Some(o) = j.get(limbs[1 - k][0]) {
            // a sleeve that touches the chest pulls the middle inwards
            let u = (e - a).normalize_or_zero();
            let side = (a - o - u * (a - o).dot(u)).normalize_or_zero();
            m += side * (-0.03 * a.distance(e) - (m - a).dot(side)).max(0.0);
        }
        j.at[l[1]].as_mut().unwrap().at = bent(a, m, e, if k > 1 { j.front } else { -j.front }, 0.015);
    }
    limbs.iter().flatten().filter_map(|i| Some((*i, old[*i]?.at.distance(j.get(*i)?)))).filter(|m| m.1 > 1e-6).collect()
}
/// The knee of a standing leg: seen from the front on the line from hip to ankle, or a clip would bend it sideways.
/// Seen from the side a guard or a fold pulls the middle of the leg forward, so a small bend counts as straight.
fn straightened(hip: Vec3, knee: Vec3, ankle: Vec3, front: Vec3) -> Vec3 {
    let along = ankle - hip;
    let long = along.length().max(1e-6);
    let u = along / long;
    let on = hip + u * (knee - hip).dot(u).clamp(0.25 * long, 0.75 * long);
    let to = (front - u * front.dot(u)).normalize_or_zero();
    on + to * ((knee - on).dot(to) - 0.05 * long).max(0.0)
}
/// A joint between two others, bent by at least `least` of their distance the way it bends in life.
pub(crate) fn bent(a: Vec3, m: Vec3, e: Vec3, to: Vec3, least: f32) -> Vec3 {
    let u = (e - a).normalize_or_zero();
    let to = to - u * to.dot(u);
    // a limb that points there cannot bend that way
    if to.length() < 0.3 { return m; }
    let to = to.normalize();
    m + to * (least * a.distance(e) - (m - a).dot(to)).max(0.0)
}

/// The upright plane that the model is a mirror image across: a point on it and its normal.
pub(crate) fn halves(b: &Body) -> Option<(Vec3, Vec3)> {
    let (_, bvh) = surface(b);
    let all: Vec<Vec3> = b.parts.iter().flat_map(|p| p.at.iter().copied()).collect();
    let near = b.bounds.radius() * 0.022;
    let share = |p: Vec3, n: Vec3, count: usize| {
        let step = (all.len() / count).max(1);
        let hits: Vec<f32> = all.par_iter().step_by(step).map(|q| bvh.nearest(mirror(*q, p, n), near).map_or(0.0, |h| 1.0 - 0.3 * h.distance / near)).collect();
        hits.iter().sum::<f32>() / hits.len().max(1) as f32
    };
    let middle = b.bounds.center();
    let size = b.bounds.radius();
    let mut best = (0.0, 0.0f32, 0.0f32);
    let mut look = |angles: &[f32], shifts: &[f32], count: usize| for a in angles { for d in shifts {
        let n = vec3(a.cos(), a.sin(), 0.0);
        let k = share(middle + n * *d, n, count);
        if k > best.0 { best = (k, *a, *d) }
    } };
    look(&(0..36).map(|i| i as f32 * std::f32::consts::PI / 36.0).collect::<Vec<_>>(), &[-0.04, -0.02, 0.0, 0.02, 0.04].map(|d| d * size), 400);
    let (a, d) = (best.1, best.2);
    best.0 = 0.0;
    let mut look = |angles: &[f32], shifts: &[f32], count: usize| for a in angles { for d in shifts {
        let n = vec3(a.cos(), a.sin(), 0.0);
        let k = share(middle + n * *d, n, count);
        if k > best.0 { best = (k, *a, *d) }
    } };
    look(&[-0.06, -0.04, -0.02, 0.0, 0.02, 0.04, 0.06].map(|x| a + x), &[-0.015, -0.0075, 0.0, 0.0075, 0.015].map(|x| d + x * size), 2500);
    // straight when it nearly is
    let quarter = std::f32::consts::FRAC_PI_2;
    let flat = (best.1 / quarter).round() * quarter;
    let a = if (best.1 - flat).abs() < 0.03 { flat } else { best.1 };
    let n = vec3(a.cos(), a.sin(), 0.0);
    log::debug!("mirror image: {best:?}");
    (best.0 > 0.72).then(|| (middle + n * best.2, n))
}

/// Mirror image across the middle of the body.
fn mirror(p: Vec3, center: Vec3, left: Vec3) -> Vec3 {
    p - left * 2.0 * (p - center).dot(left)
}
/// A character whose two sides are nearly the same gets two equal sides. Otherwise arms and legs only
/// get equal lengths, where the surer side decides.
fn even(j: &mut Joints, height: f32) {
    let left = j.left();
    let Some(center) = j.halves.or(j.middle(&[at::HIP[0], at::HIP[1], at::SHOULDER[0], at::SHOULDER[1]])) else { return };
    let body: Vec<usize> = (5..23).collect();
    let off = |j: &Joints, i: usize| Some(mirror(j.get(i)?, center, left).distance(j.get(mirrored(i))?));
    let worst = body.iter().filter(|i| **i != at::HEEL[0] && **i != at::HEEL[1]).filter_map(|i| off(j, *i)).fold(0.0, f32::max);
    // two equal halves of the mesh: what differs are mistakes
    if worst < if j.halves.is_some() { 0.3 } else { 0.07 } * height {
        j.symmetric = true;
        for i in (1..POINTS).filter(|i| mirrored(*i) >= *i) {
            let k = mirrored(i);
            // drawn hands and faces may differ: only when close
            if i >= 23 && off(j, i).is_none_or(|d| d > 0.03 * height) {
                continue;
            }
            if let (Some(a), Some(b)) = (j.at[i], j.at[k]) {
                let (wa, wb) = (a.sure.max(0.01).powi(2), b.sure.max(0.01).powi(2));
                let p = (a.at * wa + mirror(b.at, center, left) * wb) / (wa + wb);
                j.at[i] = Some(Spot { at: p, sure: a.sure.max(b.sure) });
                j.at[k] = Some(Spot { at: mirror(p, center, left), sure: a.sure.max(b.sure) });
            }
        }
        return;
    }
    for [a, b] in [[at::SHOULDER, at::ELBOW], [at::ELBOW, at::WRIST], [at::HIP, at::KNEE], [at::KNEE, at::ANKLE]] {
        let len = |j: &Joints, s: usize| Some((j.get(a[s])?.distance(j.get(b[s])?), j.at[a[s]]?.sure.min(j.at[b[s]]?.sure)));
        let (Some((l, kl)), Some((r, kr))) = (len(j, 0), len(j, 1)) else { continue };
        let (wl, wr) = (kl.max(0.02).powi(3), kr.max(0.02).powi(3));
        let want = (l * wl + r * wr) / (wl + wr);
        for (s, have) in [(0, l), (1, r)] {
            if have > 1e-6 && (have / want - 1.0).abs() > 0.12 {
                let (p, q) = (j.get(a[s]).unwrap(), j.get(b[s]).unwrap());
                if let Some(k) = j.at[b[s]].as_mut() {
                    k.at = p + (q - p) * (want / have);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Legs in one piece with a belly, guessed 5 cm behind the leg: into the middle, and never bent backwards.
    #[test]
    fn a_knee_behind_the_leg_comes_into_it() {
        let ball = Primitive::from_name("sphere").unwrap().build();
        let r = ball.bounds().size().x / 2.0;
        let tris: Vec<[u32; 3]> = ball.triangulate().0.iter().map(|t| t.map(|c| ball.corner_verts[c as usize])).collect();
        let (mut at, mut faces) = (vec![], vec![]);
        let mut rod = |a: Vec3, b: Vec3, w: f32| for i in 0..=16 {
            let (n, c) = (at.len() as u32, a.lerp(b, i as f32 / 16.0));
            at.extend(ball.positions.iter().map(|p| *p * (w / r) + c));
            faces.extend(tris.iter().map(|t| t.map(|i| i + n)));
        };
        for x in [1.0f32, -1.0] {
            rod(vec3(0.1 * x, 0.02, 0.9), vec3(0.1 * x, 0.04, 0.08), 0.07);
            rod(vec3(0.18 * x, 0.02, 1.4), vec3(0.5 * x, 0.02, 1.0), 0.045);
        }
        rod(vec3(0.0, 0.0, 0.95), vec3(0.0, 0.0, 1.6), 0.14);
        let b = Body { bounds: Aabb::from_points(&at), parts: vec![Part { object: "doll".into(), normal: vec![], uv: vec![], color: vec![], slot: vec![], paint: vec![], at, tris: faces }] };
        let mut j = Joints { at: vec![None; POINTS], face: None, front: Vec3::NEG_Y, sure: 1.0, symmetric: false, halves: None };
        for s in 0..2 {
            let x = [1.0f32, -1.0][s];
            for (i, p) in [(at::HIP[s], vec3(0.1, -0.03, 0.88)), (at::KNEE[s], vec3(0.12, 0.09, 0.5)), (at::ANKLE[s], vec3(0.1, 0.06, 0.1)), (at::SHOULDER[s], vec3(0.18, 0.02, 1.4)), (at::ELBOW[s], vec3(0.34, -0.02, 1.2)), (at::WRIST[s], vec3(0.47, 0.02, 1.04))] {
                j.at[i] = Some(Spot { at: p * vec3(x, 1.0, 1.0), sure: 0.8 });
            }
        }
        let moved = settle(&mut j, &b, 1.7);
        assert!(moved.iter().any(|m| m.0 == at::KNEE[0] && m.1 > 0.03), "{moved:?}");
        for s in 0..2 {
            let [h, k, a, sh, e, w] = [at::HIP, at::KNEE, at::ANKLE, at::SHOULDER, at::ELBOW, at::WRIST].map(|i| j.get(i[s]).unwrap());
            assert!((k.y - 0.03).abs() < 0.02 && (k.x.abs() - 0.1).abs() < 0.015, "{k}");
            let line = |a: Vec3, m: Vec3, e: Vec3| (m - a.lerp(e, (m - a).dot(e - a) / (e - a).length_squared())).y;
            assert!(line(h, k, a) < 0.0 && line(sh, e, w) > 0.0, "{h} {k} {a} {sh} {e} {w}");
            assert!((k - h).angle_between(a - k).to_degrees() < 5.0, "{h} {k} {a}");
        }
    }
    /// A robe that is open below holds no legs: the guess stays in its middle and does not go into the cloth.
    #[test]
    fn a_hip_under_a_robe_stays_there() {
        let (mut at, mut tris) = (vec![], vec![]);
        let n = 48u32;
        for k in 0..=20u32 {
            at.extend((0..n).map(|i| { let a = i as f32 / n as f32 * std::f32::consts::TAU; vec3(a.sin() * 0.3, a.cos() * 0.2, 0.08 + k as f32 * 0.045) }));
            if k > 0 { tris.extend((0..n).flat_map(|i| { let (a, b) = ((k - 1) * n + i, (k - 1) * n + (i + 1) % n); [[a, b, b + n], [a, b + n, a + n]] })); }
        }
        let b = Body { bounds: Aabb::from_points(&at), parts: vec![Part { object: "robe".into(), normal: vec![], uv: vec![], color: vec![], slot: vec![], paint: vec![], at, tris }] };
        let mut j = Joints { at: vec![None; POINTS], face: None, front: Vec3::NEG_Y, sure: 1.0, symmetric: false, halves: None };
        for (s, x) in [1.0f32, -1.0].into_iter().enumerate() {
            for (i, z) in [(at::HIP[s], 0.88), (at::KNEE[s], 0.5), (at::ANKLE[s], 0.1)] { j.at[i] = Some(Spot { at: vec3(0.1 * x, 0.04, z), sure: 0.8 }); }
        }
        settle(&mut j, &b, 1.7);
        for i in at::HIP { let h = j.get(i).unwrap(); assert!((h.y - 0.04).abs() < 0.01, "{h}"); }
    }
    #[test]
    fn mirroring_twice_is_nothing() {
        let mut seen = std::collections::HashSet::new();
        for i in 0..POINTS {
            assert_eq!(mirrored(mirrored(i)), i, "{i}");
            seen.insert(mirrored(i));
        }
        assert_eq!(seen.len(), POINTS);
    }
    #[test]
    fn lines_meet_although_some_are_wrong() {
        let eyes: Vec<Eye> = (0..12).map(|i| {
            let t = i as f32 * 0.52;
            Eye::around(Vec3::Z, vec3(t.sin(), -t.cos(), 0.2), 1.0, glam::uvec2(576, 768), 0.4)
        }).collect();
        let p = vec3(0.2, -0.1, 1.4);
        let mut rng = Rng::new(3);
        let sights: Vec<Sight> = eyes.iter().enumerate().map(|(i, eye)| {
            let noise = vec2(rng.f32() - 0.5, rng.f32() - 0.5) * 6.0;
            let wrong = if i % 3 == 0 { vec2(120.0, -70.0) } else { Vec2::ZERO };
            Sight { eye, at: eye.see(p).truncate() + noise + wrong, score: 0.8 }
        }).collect();
        let s = meet(&sights, 8.0).unwrap();
        assert!(s.at.distance(p) < 0.01, "{} is {} away", s.at, s.at.distance(p));
        assert!(s.sure > 0.5 && s.sure < 0.8, "a third was wrong: {}", s.sure);
        // two cameras in the same place know no distance
        assert!(meet(&sights[..1], 8.0).is_none());
    }
    #[test]
    fn the_middle_of_a_limb() {
        let mut m = Primitive::from_name("cylinder").unwrap().build();
        m.positions = m.positions.iter().map(|p| *p * vec3(0.1, 0.1, 1.0) + vec3(0.5, 0.0, 0.0)).collect();
        let bvh = MeshBvh::new(&m);
        let (c, r) = middle_of(&bvh, vec3(0.55, 0.03, 0.2), Vec3::Z, 0.5).unwrap();
        assert!(c.distance(vec3(0.5, 0.0, 0.2)) < 0.012, "{c}");
        assert!((r - 0.1).abs() < 0.01, "{r}");
        assert!(middle_of(&bvh, vec3(0.8, 0.0, 0.0), Vec3::Z, 0.5).is_none());
    }
}
