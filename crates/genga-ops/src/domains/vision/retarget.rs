//! Putting a [`Motion`] on a skeleton of other proportions. Bones take over directions, not
//! rotations; feet stand where they stand.

use crate::*;
use genga_core::*;
use genga_vision::{at, motion::{Motion, smooth}};
use std::{collections::HashMap, sync::Arc};

pub(super) struct How {
    /// the scene frame of the first picture, and frames from picture to picture
    pub start: f32,
    pub step: f32,
    /// anime: stronger poses, held for two drawings
    pub strong: bool,
    pub in_place: bool,
    pub hands: bool,
    pub face: bool,
    /// of the new action
    pub name: String,
}
#[derive(Default)]
pub(super) struct Done {
    pub action: String,
    pub bones: usize,
    pub expressions: Vec<String>,
    /// the film's camera at each picture, in the world of the character
    pub eyes: Vec<Affine3A>,
    pub meshes: Vec<String>,
    /// how often a foot is set down
    pub steps: usize,
    /// how far standing feet move on average per step, metres
    pub slide: f32,
}
pub(super) fn key(a: &mut Action, path: &str, frame: f32, v: &[f32], how: Interpolation) {
    for (i, v) in v.iter().enumerate() {
        a.curve_mut(path, i as u32).insert(frame, *v, how);
    }
}

/// Axes from a main direction and one that should come close to the second: columns main, second, third.
fn frame(main: Vec3, second: Vec3) -> Quat {
    let a = main.normalize_or(Vec3::X);
    let b = (second - a * second.dot(a)).try_normalize().unwrap_or_else(|| a.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(a, b, a.cross(b))).normalize()
}
/// Calm directions over time; `w` says how much each counts.
fn calm(v: &mut [Vec3], w: &[f32], radius: f32) {
    let mut c: [Vec<f32>; 3] = std::array::from_fn(|i| v.iter().map(|v| v[i]).collect());
    c.iter_mut().for_each(|c| smooth(c, w, radius));
    for (i, v) in v.iter_mut().enumerate() {
        *v = vec3(c[0][i], c[1][i], c[2][i]).try_normalize().unwrap_or(*v);
    }
}
const SIDES: [&str; 2] = ["left", "right"];
const FINGERS: [&str; 5] = ["Thumb", "Index", "Middle", "Ring", "Little"];

pub(super) fn apply(s: &mut Session, rig: &str, m: &Motion, how: &How) -> Result<Done> {
    let (a, sk) = super::super::anim::moves::skeleton(&s.doc, rig)?;
    let body = super::super::anim::body::Body::new(&a, &sk);
    let bone = |r: &str| body.roles.get(r).copied();
    let must = |r: &str| bone(r).ok_or_else(|| Error::invalid(format!("\"{rig}\" has no bone for \"{r}\"; armature.edit can set the standard human names (`humanoid`)")));
    let place = |b: usize| Vec3::from(sk.rest(b).translation);
    let [left, front, up] = body.directions();
    // world of the motion (X = left of somebody who looks at the camera) -> armature
    let axes = Mat3::from_cols(left, -front, up);
    let n = m.figures.len();
    let fps = m.fps;
    let p = |t: usize, j: usize| axes * m.figures[t].at[j];
    let mid = |t: usize, j: [usize; 2]| (p(t, j[0]) + p(t, j[1])) / 2.0;

    // the skeleton at rest
    let mut hip = [0; 2];
    let (mut knee, mut foot) = ([0; 2], [0; 2]);
    for (i, side) in SIDES.iter().enumerate() {
        hip[i] = must(&format!("{side}UpperLeg"))?;
        knee[i] = must(&format!("{side}LowerLeg"))?;
        foot[i] = must(&format!("{side}Foot"))?;
    }
    let hips = must("hips")?;
    let arms: [Option<[usize; 2]>; 2] = [0, 1].map(|i| Some([bone(&format!("{}UpperArm", SIDES[i]))?, bone(&format!("{}LowerArm", SIDES[i]))?]));
    let hand = [0, 1].map(|i| bone(&format!("{}Hand", SIDES[i])));
    let toes = [0, 1].map(|i| bone(&format!("{}Toes", SIDES[i])));
    let tail = |b: usize| sk.rest(b).transform_point3(Vec3::Y * sk.length(b));
    let middle_hip = (place(hip[0]) + place(hip[1])) / 2.0;
    let chest_top = match arms { [Some(a), Some(b)] => (place(a[0]) + place(b[0])) / 2.0, _ => bone("neck").or(bone("head")).map_or(middle_hip + up, place) };
    let trunk = frame(place(hip[0]) - place(hip[1]), chest_top - middle_hip);
    let leg: [[f32; 2]; 2] = [0, 1].map(|i| [place(hip[i]).distance(place(knee[i])), place(knee[i]).distance(place(foot[i]))]);

    // the ground under the character: the soles of its meshes, or the lowest bones
    let meshes: Vec<String> = s.doc.objects.iter().filter(|(_, o)| o.modifiers.iter().any(|x| matches!(&x.kind, ModifierKind::Armature { object: Some(r), .. } if r == rig))).map(|(n, _)| n.clone()).collect();
    let low_bones = (0..2).flat_map(|i| [Some(foot[i]), toes[i]]).flatten().map(|b| tail(b).dot(up).min(place(b).dot(up))).fold(f32::MAX, f32::min);
    let tall = (place(bone("head").unwrap_or(hips)) - place(foot[0])).dot(up).max(1e-3);
    let ground = sole(s, rig, &meshes, up, low_bones, tall)?.unwrap_or(low_bones);

    // sizes: legs decide how far a step goes
    let long = |t: usize, i: usize| p(t, at::HIP[i]).distance(p(t, at::KNEE[i])) + p(t, at::KNEE[i]).distance(p(t, at::ANKLE[i]));
    let theirs = (0..n).map(|t| long(t, 0) + long(t, 1)).sum::<f32>() / (2 * n) as f32;
    let scale = (leg[0][0] + leg[0][1] + leg[1][0] + leg[1][1]) / 2.0 / theirs.max(1e-3);
    let ankle: [f32; 2] = [0, 1].map(|i| (place(foot[i]).dot(up) - ground).max(0.0));
    // how high their ankles are over the ground when they stand
    let theirs_ankle = {
        let mut v: Vec<f32> = (0..n).flat_map(|t| (0..2).map(move |i| (t, i))).filter(|(t, i)| m.figures[*t].down[*i] == [true; 2]).map(|(t, i)| p(t, at::ANKLE[i]).dot(up)).collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.05 * theirs * 2.0)
    };

    // turns away from the rest pose, in armature space, for every picture
    let r = fps * 0.05;
    let one = vec![1.0; n];
    let line = |f: &dyn Fn(usize) -> Vec3, radius: f32| { let mut v: Vec<Vec3> = (0..n).map(|t| f(t).normalize_or(up)).collect(); calm(&mut v, &one, radius); v };
    let hip_left = line(&|t| p(t, at::HIP[0]) - p(t, at::HIP[1]), r);
    let arm_left = line(&|t| p(t, at::SHOULDER[0]) - p(t, at::SHOULDER[1]), r);
    let back = line(&|t| mid(t, at::SHOULDER) - mid(t, at::HIP), r);
    let pelvis: Vec<Quat> = (0..n).map(|t| frame(hip_left[t], back[t]) * trunk.inverse()).collect();
    let chest: Vec<Quat> = (0..n).map(|t| frame(arm_left[t], back[t]) * trunk.inverse()).collect();
    let ears = line(&|t| p(t, at::EAR[0]) - p(t, at::EAR[1]), r);
    let nose = line(&|t| (p(t, at::NOSE) + mid(t, at::EYE)) / 2.0 - mid(t, at::EAR), r);
    let head: Vec<Quat> = (0..n).map(|t| frame(ears[t], nose[t]) * frame(left, front).inverse()).collect();

    let mut turns: HashMap<usize, Vec<Quat>> = HashMap::new();
    turns.insert(hips, pelvis.clone());
    let spine: Vec<usize> = ["spine", "chest", "upperChest"].iter().filter_map(|r| bone(r)).collect();
    for (k, b) in spine.iter().enumerate() {
        let w = (k + 1) as f32 / spine.len() as f32;
        turns.insert(*b, (0..n).map(|t| pelvis[t].slerp(chest[t], w)).collect());
    }
    if let Some(b) = bone("head") { turns.insert(b, head.clone()); }
    if let Some(b) = bone("neck") { turns.insert(b, (0..n).map(|t| chest[t].slerp(head[t], 0.4)).collect()); }

    // two long bones and the hinge between them
    let limb = |joints: [usize; 3], bones: [usize; 3], swing_to: Vec3, usual: &dyn Fn(usize, Vec3) -> Vec3| {
        let rest = [place(bones[1]) - place(bones[0]), place(bones[2]) - place(bones[1])];
        let hinge = rest[0].normalize_or(up).cross(swing_to);
        let mut a: Vec<Vec3> = (0..n).map(|t| (p(t, joints[1]) - p(t, joints[0])).normalize_or(-up)).collect();
        let mut b: Vec<Vec3> = (0..n).map(|t| (p(t, joints[2]) - p(t, joints[1])).normalize_or(-up)).collect();
        calm(&mut a, &one, r * 0.7);
        calm(&mut b, &one, r * 0.7);
        // a straight limb does not say where its hinge is
        let mut h: Vec<Vec3> = (0..n).map(|t| {
            let c = a[t].cross(b[t]);
            let w = ((c.length() - 0.12) / 0.3).clamp(0.0, 1.0);
            let u = usual(t, a[t]);
            // never let it flip over
            let c = c.normalize_or_zero();
            let w = if c.dot(u) < -0.5 { w * 0.3 } else { w };
            (c * w + u * (1.0 - w)).normalize_or(u)
        }).collect();
        calm(&mut h, &one, r * 1.5);
        let turn = |d: &[Vec3], rest: Vec3| -> Vec<Quat> { (0..n).map(|t| frame(d[t], h[t]) * frame(rest, hinge).inverse()).collect() };
        (turn(&a, rest[0]), turn(&b, rest[1]), h)
    };
    for i in 0..2 {
        let Some(b) = arms[i] else { continue };
        let end = hand[i].unwrap_or(b[1]);
        let rest = (place(b[1]) - place(b[0])).normalize_or(left);
        let hinge = rest.cross(front).normalize_or(up);
        // the arm swung out of its rest pose without twisting
        let usual = |t: usize, d: Vec3| { let d0 = chest[t] * rest; Quat::from_rotation_arc(d0, d) * chest[t] * hinge };
        let (up_arm, low_arm, _) = limb([at::SHOULDER[i], at::ELBOW[i], at::WRIST[i]], [b[0], b[1], end], front, &usual);
        if let Some(c) = bone(&format!("{}Shoulder", SIDES[i])) {
            // collar bones rise with the arms
            turns.insert(c, (0..n).map(|t| {
                let high = (up_arm[t] * rest).dot(chest[t] * up).clamp(-1.0, 1.0).asin() - rest.dot(up).clamp(-1.0, 1.0).asin();
                let k = (high.to_degrees() * 0.2).clamp(-6.0, 18.0).to_radians();
                Quat::from_axis_angle(chest[t] * front, if i == 0 { -k } else { k }) * chest[t]
            }).collect());
        }
        let mut wrist: Vec<Quat> = low_arm.clone();
        let mut twist = vec![0f32; n];
        if let (Some(h), true) = (hand[i], how.hands) {
            let role = |f: &str, part: &str| bone(&format!("{}{f}{part}", SIDES[i])).map(place);
            let knuckle = role("Middle", "Proximal").or(role("Index", "Proximal"));
            let along = knuckle.map_or(place(h) - place(b[1]), |k| k - place(h)).normalize_or(rest);
            let palm = match (role("Index", "Proximal"), role("Little", "Proximal").or(role("Ring", "Proximal"))) {
                (Some(a), Some(b)) => (a - b).cross(along) * if i == 0 { -1.0 } else { 1.0 },
                _ => hinge * if i == 0 { 1.0 } else { -1.0 },
            };
            let from = frame(along, palm).inverse();
            let w: Vec<f32> = m.figures.iter().map(|f| f.hands[i].map_or(0.0, |h| ((h.sure - 0.15) / 0.3).clamp(0.0, 1.0))).collect();
            let mut soft = w.clone();
            smooth(&mut soft, &one, r * 1.5);
            for t in 0..n {
                let Some(h) = &m.figures[t].hands[i] else { continue };
                let mut q = frame(axes * h.along, axes * h.palm) * from;
                // no further than a wrist can
                let bend = (low_arm[t].inverse() * q).normalize();
                let (axis, angle) = (if bend.w < 0.0 { -bend } else { bend }).to_axis_angle();
                q = low_arm[t] * Quat::from_axis_angle(axis, angle.min(2.0));
                wrist[t] = low_arm[t].slerp(q, soft[t]);
                // the forearm carries half of the twist
                let d = low_arm[t].inverse() * wrist[t];
                let axis = (place(end) - place(b[1])).normalize_or(rest);
                let v = vec3(d.x, d.y, d.z).dot(axis);
                twist[t] = 2.0 * v.atan2(d.w.abs() * if d.w < 0.0 { -1.0 } else { 1.0 });
                if twist[t] > std::f32::consts::PI { twist[t] -= std::f32::consts::TAU }
                if twist[t] < -std::f32::consts::PI { twist[t] += std::f32::consts::TAU }
            }
            smooth(&mut twist, &one, r);
        }
        let axis = (place(end) - place(b[1])).normalize_or(rest);
        let low_arm = low_arm.iter().zip(&twist).map(|(q, t)| *q * Quat::from_axis_angle(axis, t.clamp(-1.6, 1.6) * 0.5)).collect();
        turns.insert(b[0], up_arm);
        turns.insert(b[1], low_arm);
        if let Some(h) = hand[i] { turns.insert(h, wrist); }
    }
    // legs
    let mut feet: [Vec<Quat>; 2] = [vec![], vec![]];
    let mut toe_turn: [Vec<Quat>; 2] = [vec![], vec![]];
    for i in 0..2 {
        let toe = |t: usize| (p(t, at::BIG_TOE[i]) + p(t, at::SMALL_TOE[i])) / 2.0;
        let mut ahead: Vec<Vec3> = (0..n).map(|t| (toe(t) - p(t, at::HEEL[i])).normalize_or(pelvis[t] * front)).collect();
        calm(&mut ahead, &one, r);
        let (thigh, shin, h) = limb([at::HIP[i], at::KNEE[i], at::ANKLE[i]], [hip[i], knee[i], foot[i]], -front, &|t, d| d.cross(-(ahead[t] + pelvis[t] * front)).normalize_or(pelvis[t] * left));
        let rest = { let v = toes[i].map_or(tail(foot[i]), place) - place(foot[i]); (v - up * v.dot(up)).normalize_or(front) };
        for t in 0..n {
            let [heel, tip] = m.figures[t].down[i];
            let mut f = ahead[t];
            if heel && tip { f = (f - up * f.dot(up)).normalize_or(f) }
            let flat = (f - up * f.dot(up)).normalize_or(f);
            // the sole lies across the hinge of the knee
            let side = h[t] - flat * h[t].dot(flat);
            let side = if heel || tip { side - up * side.dot(up) } else { side };
            feet[i].push(frame(f, side) * frame(rest, rest.cross(-up).normalize_or(left)).inverse());
            toe_turn[i].push(if tip && !heel { frame(flat, side) * frame(rest, rest.cross(-up).normalize_or(left)).inverse() } else { feet[i][t] });
        }
        turns.insert(hip[i], thigh);
        turns.insert(knee[i], shin);
    }
    if how.strong {
        let all: Vec<usize> = turns.keys().copied().filter(|b| !hip.contains(b) && !knee.contains(b)).collect();
        let old = turns.clone();
        for b in all {
            // against the parent, so that the body does not fly apart
            let parent = std::iter::successors(sk.parent(b), |p| sk.parent(*p)).find(|p| old.contains_key(p));
            let own: Vec<Quat> = (0..n).map(|t| parent.map_or(Quat::IDENTITY, |p| old[&p][t]).inverse() * old[&b][t]).collect();
            let usual = calm_turns(&own, fps * 0.45);
            let stronger: Vec<Quat> = own.iter().zip(&usual).map(|(q, u)| { let d = u.inverse() * *q; let d = if d.w < 0.0 { -d } else { d }; let v = d.to_scaled_axis(); *u * Quat::from_scaled_axis(v * 1.3f32.min(1.0 + 0.25 / v.length().max(0.1))) }).collect();
            turns.insert(b, stronger);
        }
        // put them together again, parents first
        for &b in sk.order() {
            if let (Some(parent), true) = (std::iter::successors(sk.parent(b), |p| sk.parent(*p)).find(|p| old.contains_key(p)), old.contains_key(&b) && !hip.contains(&b) && !knee.contains(&b)) {
                let q: Vec<Quat> = (0..n).map(|t| turns[&parent][t] * turns[&b][t]).collect();
                turns.insert(b, q);
            }
        }
    }

    // where the hips go
    let first = p(0, at::HIP[0]).midpoint(p(0, at::HIP[1]));
    let flat = |v: Vec3| v - up * v.dot(up);
    let rest_foot = (ankle[0] + ankle[1]) / 2.0;
    let mut root: Vec<Vec3> = (0..n).map(|t| {
        let c = mid(t, at::HIP);
        let way = if how.in_place { Vec3::ZERO } else { flat(c - first) * scale };
        way + up * (ground + rest_foot + (c.dot(up) - theirs_ankle) * scale) + flat(middle_hip)
    }).collect();
    let mut line_r: [Vec<f32>; 3] = std::array::from_fn(|k| root.iter().map(|r| r[k]).collect());
    line_r.iter_mut().for_each(|c| smooth(c, &one, r * 0.7));
    (0..n).for_each(|t| root[t] = vec3(line_r[0][t], line_r[1][t], line_r[2][t]));

    // feet: where the angles put them, then pinned while they stand
    let q = turns.clone();
    let offset = |t: usize, i: usize| q[&hips][t] * (place(hip[i]) - middle_hip);
    let mut ankles: [Vec<Vec3>; 2] = [0, 1].map(|i| (0..n).map(|t| root[t] + offset(t, i) + q[&hip[i]][t] * (place(knee[i]) - place(hip[i])) + q[&knee[i]][t] * (place(foot[i]) - place(knee[i]))).collect());
    let mut steps = 0;
    let mut slide = (0.0, 0.0);
    for i in 0..2 {
        let heel = place(foot[i]) - up * ankle[i] - { let v = toes[i].map_or(tail(foot[i]), place) - place(foot[i]); flat(v) * 0.3 };
        let tip = { let v = toes[i].map_or(tail(foot[i]), place); v - up * (v.dot(up) - ground) };
        // from the ankle to the two points that touch the ground
        let touch = [heel - place(foot[i]), tip - place(foot[i])];
        let spot = |t: usize, k: usize, ankles: &[Vec3]| ankles[t] + feet[i][t] * touch[k];
        let mut shift: Vec<Option<Vec3>> = vec![None; n];
        let mut a = 0;
        while a < n {
            let on = |t: usize| m.figures[t].down[i].iter().any(|d| *d);
            if !on(a) || how.in_place { a += 1; continue }
            let b = (a..n).find(|t| !on(*t)).unwrap_or(n);
            steps += 1;
            // the foot rolls from the heel to the toes: each point has its place, the second follows from the first
            let mut pins: [Option<Vec3>; 2] = [None; 2];
            for t in a..b {
                let down = m.figures[t].down[i];
                for k in 0..2 {
                    if down[k] && pins[k].is_none() {
                        let at = match pins[1 - k] {
                            Some(other) if down[1 - k] => other + feet[i][t] * (touch[k] - touch[1 - k]),
                            _ => {
                                let e = (t..b).find(|u| !m.figures[*u].down[i][k]).unwrap_or(b);
                                (t..e).map(|u| spot(u, k, &ankles[i])).sum::<Vec3>() / (e - t) as f32
                            }
                        };
                        pins[k] = Some(at - up * (at.dot(up) - ground));
                    }
                    if !down[k] { pins[k] = None }
                }
                let goals: Vec<Vec3> = (0..2).filter_map(|k| Some(pins[k]? - feet[i][t] * touch[k])).collect();
                if !goals.is_empty() {
                    shift[t] = Some(goals.iter().sum::<Vec3>() / goals.len() as f32 - ankles[i][t]);
                }
            }
            a = b;
        }
        // in between the correction fades from one stand to the next
        let known: Vec<usize> = (0..n).filter(|t| shift[*t].is_some()).collect();
        let fade = (fps * 0.25).max(1.0);
        for t in 0..n {
            let v = shift[t].unwrap_or_else(|| {
                let get = |k: Option<&usize>| k.map(|k| (shift[*k].unwrap_or_default(), t.abs_diff(*k) as f32));
                let i = known.partition_point(|k| *k < t);
                let near = |x: f32| (1.0 - x / fade).clamp(0.0, 1.0);
                match (get(i.checked_sub(1).and_then(|i| known.get(i))), get(known.get(i))) {
                    (Some((a, x)), Some((b, y))) if x + y < 2.0 * fade => a.lerp(b, { let k = x / (x + y); k * k * (3.0 - 2.0 * k) }),
                    (a, b) => a.map_or(Vec3::ZERO, |(v, x)| v * near(x)) + b.map_or(Vec3::ZERO, |(v, x)| v * near(x)),
                }
            });
            ankles[i][t] += v;
            // nothing goes through the floor
            let low = (0..2).map(|k| (ankles[i][t] + feet[i][t] * touch[k]).dot(up)).fold(f32::MAX, f32::min);
            if low < ground { ankles[i][t] += up * (ground - low) }
        }
        for t in 1..n {
            for k in 0..2 {
                if m.figures[t].down[i][k] && m.figures[t - 1].down[i][k] { slide.0 += spot(t, k, &ankles[i]).distance(spot(t - 1, k, &ankles[i])) }
            }
        }
    }
    slide.1 = steps as f32;
    // a leg that cannot reach its place pulls the hips down
    let mut drop: Vec<f32> = (0..n).map(|t| {
        let short = |d: f32| (0..2).any(|i| (root[t] - up * d + offset(t, i)).distance(ankles[i][t]) > (leg[i][0] + leg[i][1]) * 0.998);
        let max = (leg[0][0] + leg[0][1]) * 0.35;
        (0..=35).map(|k| k as f32 / 35.0 * max).find(|d| !short(*d)).unwrap_or(0.0)
    }).collect();
    let old = drop.clone();
    let w = (fps * 0.12).ceil() as usize;
    (0..n).for_each(|t| drop[t] = old[t.saturating_sub(w)..(t + w + 1).min(n)].iter().copied().fold(0.0, f32::max));
    smooth(&mut drop, &one, fps * 0.08);
    (0..n).for_each(|t| root[t] -= up * drop[t]);
    for i in 0..2 {
        let (rest_a, rest_b) = (place(knee[i]) - place(hip[i]), place(foot[i]) - place(knee[i]));
        let hinge = rest_a.normalize_or(up).cross(-front);
        for t in 0..n {
            let h = root[t] + offset(t, i);
            let d = ankles[i][t] - h;
            let [l1, l2] = leg[i];
            let far = d.length().clamp((l1 - l2).abs() * 1.001 + 1e-5, (l1 + l2) * 0.9995);
            let dir = d.normalize_or(-up);
            // the old hinge, square to the new direction
            let n0 = q[&hip[i]][t] * hinge;
            let axis = (n0 - dir * n0.dot(dir)).normalize_or(left);
            let along = (l1 * l1 - l2 * l2 + far * far) / (2.0 * far);
            let out = (l1 * l1 - along * along).max(0.0).sqrt();
            // thigh x hinge points forward, where the knee goes
            let k = dir * along + dir.cross(axis).normalize_or(front) * out;
            turns.get_mut(&hip[i]).unwrap()[t] = frame(k, axis) * frame(rest_a, hinge).inverse();
            turns.get_mut(&knee[i]).unwrap()[t] = frame(dir * far - k, axis) * frame(rest_b, hinge).inverse();
        }
        turns.insert(foot[i], feet[i].clone());
        if let Some(b) = toes[i] { turns.insert(b, toe_turn[i].clone()); }
    }

    // write it down
    let action = unique_name(&how.name, |n| s.doc.actions.contains_key(n));
    let mut act = Action::default();
    let hold = if how.strong { ((24.0 / 12.0) * fps / 24.0).round().max(1.0) as usize } else { 1 };
    let style = if hold > 1 { Interpolation::Constant } else { Interpolation::Bezier };
    let mut last: HashMap<usize, Quat> = HashMap::new();
    let mut moved = IndexSet::new();
    let face_names: Vec<&str> = a.expressions.keys().map(|k| &**k).collect();
    let mut faces: IndexSet<String> = IndexSet::new();
    let paths: Vec<[String; 2]> = (0..a.bones.len()).map(|b| ["location", "rotation_quaternion"].map(|f| format!("pose.bones[{}].{f}", props::quote(sk.name(b))))).collect();
    for t in (0..n).step_by(hold) {
        let f = how.start + t as f32 * how.step;
        let mut posed: Vec<Affine3A> = (0..a.bones.len()).map(|b| sk.rest(b)).collect();
        for &b in sk.order() {
            let c = sk.carried(b, &posed);
            posed[b] = c;
            let new = if let Some(q) = turns.get(&b) {
                let turn = q[t] * sk.rest(b).to_scale_rotation_translation().1;
                let at = if b == hips { root[t] + q[t] * (place(hips) - middle_hip) } else { c.translation.into() };
                Affine3A::from_rotation_translation(turn, at)
            } else if let Some(deg) = finger(&body, b, m, t, how.hands) {
                c * Affine3A::from_quat(body.turn(b, deg))
            } else {
                continue;
            };
            let (at, turn, _) = sk.channels(b, &new, &posed);
            posed[b] = new;
            let turn = match last.get(&b) { Some(l) if l.dot(turn) < 0.0 => -turn, _ => turn };
            last.insert(b, turn);
            moved.insert(b);
            key(&mut act, &paths[b][1], f, &[turn.w, turn.x, turn.y, turn.z], style);
            if b == hips { key(&mut act, &paths[b][0], f, &at.to_array(), style) }
        }
        if let (Some(x), true) = (&m.figures[t].face, how.face) {
            let round = (1.0 - x.wide.abs()).max(0.0);
            let both = !face_names.contains(&"blinkLeft") || !face_names.contains(&"blinkRight");
            let values = [
                ("blink", if both { x.blink[0].min(x.blink[1]) } else { 0.0 }), ("blinkLeft", x.blink[0]), ("blinkRight", x.blink[1]),
                ("aa", x.open * round.max(0.4)), ("ou", x.open.max(0.25) * (-x.wide).max(0.0)), ("ih", x.open.max(0.15) * x.wide.max(0.0)),
                ("surprised", (x.brow - 0.35).max(0.0) * 0.8), ("angry", (-x.brow - 0.5).max(0.0) * 0.6),
            ];
            for (name, v) in values {
                if face_names.contains(&name) && !(name == "blink" && !both) {
                    faces.insert(name.to_string());
                    key(&mut act, &format!("expressions[{}]", props::quote(name)), f, &[(v * 100.0).round() / 100.0], style);
                }
            }
        }
    }
    act.fcurves.iter_mut().for_each(|c| c.update_handles());
    s.doc.actions.insert(action.clone(), Arc::new(act));
    let o = s.doc.object_mut(rig)?;
    let before = o.animation.action.replace(action.clone());
    for b in &moved {
        o.pose.bones.entry(sk.name(*b).to_string()).or_default().rotation_mode = RotationMode::Quaternion;
    }
    if let Some(b) = before { s.note(format!("\"{rig}\" had the action \"{b}\"; it is kept in the file but no longer plays")); }

    // the film's camera in the world of the character
    let world = s.matrix_world(rig)?;
    let back = Mat3A::from(axes);
    let eyes = m.eyes.iter().map(|e| {
        let at = axes * Vec3::from(e.translation) - flat(first);
        let at = flat(at) * scale + flat(middle_hip) + up * (ground + rest_foot + (at.dot(up) - theirs_ankle) * scale);
        let w = world * Affine3A::from_mat3_translation(Mat3::from(back * e.matrix3), at);
        let (_, q, t) = w.to_scale_rotation_translation();
        Affine3A::from_rotation_translation(q, t)
    }).collect();
    Ok(Done { action, bones: moved.len(), expressions: faces.into_iter().collect(), eyes, meshes, steps, slide: slide.0 / f32::max(slide.1, 1.0) })
}

fn calm_turns(q: &[Quat], radius: f32) -> Vec<Quat> {
    let one = vec![1.0; q.len()];
    let mut last = Quat::IDENTITY;
    let mut c = vec![vec![0f32; q.len()]; 4];
    for (t, q) in q.iter().enumerate() {
        let q = if q.dot(last) < 0.0 { -*q } else { *q };
        last = q;
        q.to_array().iter().enumerate().for_each(|(k, v)| c[k][t] = *v);
    }
    c.iter_mut().for_each(|c| smooth(c, &one, radius));
    (0..q.len()).map(|t| Quat::from_xyzw(c[0][t], c[1][t], c[2][t], c[3][t]).normalize()).collect()
}

/// The angles of a finger bone; loosely bent when the hand was not seen.
fn finger(body: &super::super::anim::body::Body, b: usize, m: &Motion, t: usize, hands: bool) -> Option<[f32; 3]> {
    let role = body.role(b)?;
    let side = role.starts_with("right") as usize;
    let f = FINGERS.iter().position(|f| role[SIDES[side].len()..].starts_with(f))?;
    let usual = [[5.0, 12.0], [18.0, 25.0], [20.0, 28.0], [22.0, 30.0], [24.0, 30.0]][f];
    let [a, c] = match &m.figures[t].hands[side] {
        Some(h) if hands => { let w = ((h.sure - 0.15) / 0.3).clamp(0.0, 1.0); [0, 1].map(|k| usual[k] * (1.0 - w) + h.curl[f][k].to_degrees() * w) }
        _ => usual,
    };
    let (a, c) = (a.clamp(-15.0, 90.0), c.clamp(0.0, 100.0));
    Some([match role { r if r.ends_with("Metacarpal") => a * 0.3, r if r.ends_with("Proximal") => a, r if r.ends_with("Intermediate") => c, _ if f == 0 => c, _ => c * 0.7 }, 0.0, 0.0])
}

/// The height of the soles at rest, if the character has a body.
fn sole(s: &mut Session, rig: &str, meshes: &[String], up: Vec3, bones: f32, tall: f32) -> Result<Option<f32>> {
    if meshes.is_empty() {
        return Ok(None);
    }
    let o = s.doc.object(rig)?;
    let (pose, anim) = (o.pose.clone(), o.animation.clone());
    let o = s.doc.object_mut(rig)?;
    o.pose = Default::default();
    o.animation = Default::default();
    let e = s.eval();
    let world = s.matrix_world(rig);
    let b = genga_vision::views::Body::of(&s.doc, &e, Some(meshes));
    let o = s.doc.object_mut(rig)?;
    o.pose = pose;
    o.animation = anim;
    let back = world?.inverse();
    let c = |i: usize| vec3(if i & 1 == 0 { b.bounds.min.x } else { b.bounds.max.x }, if i & 2 == 0 { b.bounds.min.y } else { b.bounds.max.y }, if i & 4 == 0 { b.bounds.min.z } else { b.bounds.max.z });
    let low = (0..8).map(|i| back.transform_point3(c(i)).dot(up)).fold(f32::MAX, f32::min);
    // a long skirt or a stand below the feet is not the ground
    Ok((low.is_finite() && (low - bones).abs() < 0.08 * tall).then_some(low))
}
