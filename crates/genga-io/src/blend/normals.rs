//! Custom normals. A .blend file keeps them as two short numbers per corner, measured inside the
//! "fan" of smooth faces around the vertex. Found by comparing what Blender wrote for known normals:
//!
//! - the pole is the fan's own normal (face normals weighted by corner angle);
//! - the first number is the angle from the pole, in units of the mean angle between the pole and
//!   the fan's edges (1 = that far), counted backwards from a full turn when negative;
//! - the second is the turn around the pole, from the fan's first edge, in units of the angle the
//!   fan covers (a closed fan: a full turn, starting at its lowest corner).

use genga_core::*;
use rayon::prelude::*;
use std::f32::consts::{PI, TAU};

pub enum Custom {
    Packed(Vec<[i16; 2]>),
    Free(Vec<Vec3>),
}

pub fn custom(normals: &Option<Custom>, m: &mut Mesh) {
    match normals {
        Some(Custom::Free(n)) if n.len() == m.corner_verts.len() => {
            m.corner_normals = n.iter().map(|n| n.normalize_or(Vec3::Z)).collect::<Vec<_>>().into();
        }
        Some(Custom::Packed(p)) if p.len() == m.corner_verts.len() && p.iter().any(|p| *p != [0, 0]) => m.corner_normals = unpack(p, m).into(),
        _ => {}
    }
}

fn unpack(packed: &[[i16; 2]], m: &Mesh) -> Vec<Vec3> {
    let nc = m.corner_verts.len();
    let faces: Vec<Vec3> = (0..m.face_count()).into_par_iter().map(|f| m.face_normal_raw(f).normalize_or_zero()).collect();
    let mut face_of = vec![0u32; nc];
    let mut before = vec![0u32; nc];
    let mut uses = vec![0u8; m.edges.len()];
    for f in 0..m.face_count() {
        let (a, b) = (m.face_offsets[f], m.face_offsets[f + 1]);
        for c in a..b {
            face_of[c as usize] = f as u32;
            before[c as usize] = if c == a { b - 1 } else { c - 1 };
            let u = &mut uses[m.corner_edges[c as usize] as usize];
            *u = u.saturating_add(1);
        }
    }
    let smooth = |c: usize| m.face_smooth.get(face_of[c] as usize).is_none_or(|s| *s != 0);
    let soft = |e: u32| uses[e as usize] == 2 && m.edge_sharp.get(e as usize).is_none_or(|s| *s == 0);
    // corners sorted by vertex
    let mut start = vec![0u32; m.positions.len() + 1];
    m.corner_verts.iter().for_each(|v| start[*v as usize + 1] += 1);
    (1..start.len()).for_each(|i| start[i] += start[i - 1]);
    let mut at = start.clone();
    let mut by_vertex = vec![0u32; nc];
    for (c, v) in m.corner_verts.iter().enumerate() {
        by_vertex[at[*v as usize] as usize] = c as u32;
        at[*v as usize] += 1;
    }
    let mut out = vec![Vec3::Z; nc];
    let results: Vec<Vec<(u32, Vec3)>> = (0..m.positions.len()).into_par_iter().with_min_len(1024).map(|v| {
        let corners = &by_vertex[start[v] as usize..start[v + 1] as usize];
        let first = |c: u32| m.corner_edges[c as usize];
        let last = |c: u32| m.corner_edges[before[c as usize] as usize];
        // the corner on the other side of this corner's last edge, or of its first
        let next = |c: u32| corners.iter().copied().find(|d| *d != c && first(*d) == last(c) && soft(last(c)) && smooth(c as usize) && smooth(*d as usize));
        let previous = |c: u32| corners.iter().copied().find(|d| *d != c && last(*d) == first(c) && soft(first(c)) && smooth(c as usize) && smooth(*d as usize));
        let mut done: Vec<u32> = vec![];
        let mut all = vec![];
        for &c in corners {
            if done.contains(&c) {
                continue;
            }
            let mut begin = c;
            let mut closed = false;
            for _ in 0..corners.len() {
                match previous(begin) {
                    Some(p) if p == c => {
                        closed = true;
                        begin = c;
                        break;
                    }
                    Some(p) => begin = p,
                    None => break,
                }
            }
            let mut fan = vec![begin];
            while let Some(n) = next(*fan.last().unwrap()).filter(|n| !fan.contains(n)) {
                fan.push(n);
            }
            done.extend(&fan);
            let along = |e: u32| {
                let [a, b] = m.edges[e as usize];
                (m.positions[(if a as usize == v { b } else { a }) as usize] - m.positions[v]).normalize_or_zero()
            };
            let mut edges: Vec<Vec3> = fan.iter().map(|c| along(first(*c))).collect();
            let end = along(last(*fan.last().unwrap()));
            let mut pole = Vec3::ZERO;
            for (i, c) in fan.iter().enumerate() {
                let to = edges.get(i + 1).copied().unwrap_or(if closed { edges[0] } else { end });
                pole += faces[face_of[*c as usize] as usize] * edges[i].dot(to).clamp(-1.0, 1.0).acos();
            }
            let pole = pole.normalize_or(Vec3::Z);
            if !closed {
                edges.push(end);
            }
            let unit = edges.iter().map(|e| e.dot(pole).clamp(-1.0, 1.0).acos()).sum::<f32>() / edges.len() as f32;
            let flat = |d: Vec3| (d - pole * d.dot(pole)).normalize_or_zero();
            let x = flat(edges[0]);
            let y = pole.cross(x);
            let mut span = if closed { TAU } else { let e = flat(end); e.dot(y).atan2(e.dot(x)).rem_euclid(TAU) };
            if span < 1e-4 {
                span = TAU;
            }
            for &c in &fan {
                let [a, b] = packed[c as usize].map(|v| (v as f32 / 32767.0).max(-1.0));
                let n = if [a, b] == [0.0, 0.0] || x == Vec3::ZERO {
                    pole
                } else {
                    let turn = |v: f32, unit: f32| if v > 0.0 { v * unit } else { TAU + v * (TAU - unit) };
                    let tilt = if a == 0.0 { 0.0 } else { turn(a, unit.clamp(1e-3, PI)) };
                    let around = if b == 0.0 { 0.0 } else { turn(b, span) };
                    let (s, c) = around.sin_cos();
                    pole * tilt.cos() + (x * c + y * s) * tilt.sin()
                };
                all.push((c, n.normalize_or(pole)));
            }
        }
        all
    }).collect();
    for (c, n) in results.into_iter().flatten() {
        out[c as usize] = n;
    }
    out
}
