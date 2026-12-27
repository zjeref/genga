//! The same trees for low-poly games: closed crowns with flat faces, one small picture with their colours, no holes and no cards.

use crate::{bark::Skin, grow::{Skeleton, grow}, kind::{Fine, Form, Kind, Wish}, paint::{Picture, clouds, hex, png}, tree::{Part, Pictures, Tree, bark_name, steps, within}, wood::{Sway, Wood}};
use genga_core::*;
use std::{collections::HashMap, f32::consts::TAU};

const TONES: usize = 8;
/// Rows of the picture: leaves, bark.
fn tone(row: usize, k: f32) -> Vec2 {
    vec2((k.clamp(0.0, 0.999) * TONES as f32).floor() + 0.5, 1.5 - row as f32) / vec2(TONES as f32, 2.0)
}
/// A ball of triangles: 20, or 80 when cut once more.
fn ball(cut: usize) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let g = (1.0 + 5f32.sqrt()) / 2.0;
    let mut p: Vec<Vec3> = [[-1.0, g, 0.0], [1.0, g, 0.0], [-1.0, -g, 0.0], [1.0, -g, 0.0], [0.0, -1.0, g], [0.0, 1.0, g], [0.0, -1.0, -g], [0.0, 1.0, -g], [g, 0.0, -1.0], [g, 0.0, 1.0], [-g, 0.0, -1.0], [-g, 0.0, 1.0]].iter().map(|v| Vec3::from(*v).normalize()).collect();
    let mut t: Vec<[u32; 3]> = vec![[0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8], [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1]];
    for _ in 0..cut {
        let mut known: HashMap<(u32, u32), u32> = HashMap::new();
        let mut mid = |a: u32, b: u32, p: &mut Vec<Vec3>| *known.entry((a.min(b), a.max(b))).or_insert_with(|| { p.push(((p[a as usize] + p[b as usize]) / 2.0).normalize()); p.len() as u32 - 1 });
        t = t.iter().flat_map(|[a, b, c]| { let (x, y, z) = (mid(*a, *b, &mut p), mid(*b, *c, &mut p), mid(*c, *a, &mut p)); [[*a, x, z], [*b, y, x], [*c, z, y], [x, y, z]] }).collect();
    }
    (p, t)
}
/// Every triangle with its own corners, so that it is flat.
fn put(p: &mut Part, points: &[Vec3], triangles: &[[u32; 3]], color: impl Fn(Vec3) -> [f32; 4], uv: impl Fn(Vec3, Vec3, usize) -> Vec2) -> Vec<[u32; 3]> {
    triangles.iter().enumerate().map(|(i, t)| {
        let q = t.map(|i| points[i as usize]);
        let n = (q[1] - q[0]).cross(q[2] - q[0]).normalize_or(Vec3::Z);
        let mid = (q[0] + q[1] + q[2]) / 3.0;
        let base = p.points.len() as u32;
        for a in q { p.points.push(a); p.normals.push(n); p.uvs.push(uv(mid, n, i)); p.colors.push(color(a)) }
        [base, base + 1, base + 2]
    }).collect()
}
/// One solid of the crown: its points, its triangles, the phase it moves with.
struct Solid { points: Vec<Vec3>, triangles: Vec<[u32; 3]>, phase: f32 }

fn crown(k: &Kind, sk: &Skeleton, cut: usize, seed: u64) -> Vec<Solid> {
    let h = sk.height;
    let mut r = Rng::new(seed ^ 0x10E);
    match k.form {
        Form::Crown => sk.clumps.iter().map(|b| {
            let (p, t) = ball(cut);
            let at = [r.range(0.0, 50.0), r.range(0.0, 50.0)];
            let turn = Quat::from_rotation_z(r.range(0.0, TAU));
            // lumps of a crown are flat below and uneven all around
            let points = p.iter().map(|d| {
                let bump = 1.0 + 0.3 * (clouds(vec2(d.x * 0.8 + d.z * 0.3 + at[0], d.y * 0.8 - d.z * 0.4 + at[1]) * 0.37, [4096, 4096], 1, 3) - 0.5) + 0.1 * ((d.x * 5.0 + at[0]).sin() * (d.y * 4.0 + d.z * 3.0 + at[1]).cos());
                b.center + turn * (*d * vec3(1.0, 1.0, if d.z < 0.0 { 0.62 } else { 1.0 })) * b.radii * bump
            }).collect();
            Solid { points, triangles: t, phase: r.f32() }
        }).collect(),
        Form::Whorls => {
            let floors = if cut > 0 { 5 } else { 3 };
            let sides = if cut > 0 { 9 } else { 6 };
            let trunk = &sk.limbs[0];
            (0..floors).map(|i| {
                let (a, b) = (i as f32 / floors as f32, (i as f32 + 1.0) / floors as f32);
                let z = |t: f32| lerp(k.clear * h + 0.04 * h, h, t);
                let wide = k.wide * h * (1.0 - a).powf(0.85) * 1.05 + 0.02 * h;
                let axis = |z: f32| trunk.point(z + 0.05 * h).truncate();
                let first = r.range(0.0, TAU);
                let peak = z((b + 0.45 / floors as f32).min(1.02));
                let mut points = vec![axis(peak).extend(peak), axis(z(a)).extend(z(a) + 0.03 * h)];
                for j in 0..sides { let e = first + j as f32 / sides as f32 * TAU; let w = wide * r.range(0.86, 1.1); points.push(axis(z(a)).extend(0.0) + vec3(e.cos() * w, e.sin() * w, z(a) + r.range(-0.02, 0.015) * h)) }
                let triangles = (0..sides as u32).flat_map(|j| { let (x, y) = (2 + j, 2 + (j + 1) % sides as u32); [[0, x, y], [1, y, x]] }).collect();
                Solid { points, triangles, phase: r.f32() }
            }).collect()
        }
        Form::Palm => {
            let trunk = &sk.limbs[0];
            let top = trunk.point(trunk.length());
            let n = if cut > 0 { 9 } else { 6 };
            (0..n).map(|i| {
                let turn = i as f32 * TAU / n as f32 + r.range(-0.2, 0.2);
                let w = crate::strip::Way { foot: top, turn, rise: r.range(0.15, 0.75), droop: 1.5, late: 2.0, length: k.wide * h * r.range(0.85, 1.05), pieces: 3 };
                let (line, _) = w.line();
                let side = vec3(-turn.sin(), turn.cos(), 0.0) * k.card * h * 0.85;
                // a roof along the line: two faces above, two below, closed at both ends
                let mut points = vec![line[0], line[3]];
                for j in [1, 2] { points.extend([line[j] + Vec3::Z * 0.012 * h, line[j] + side - Vec3::Z * 0.02 * h, line[j] - side - Vec3::Z * 0.02 * h, line[j] - Vec3::Z * 0.006 * h]) }
                let mut triangles = vec![];
                for (a, b) in [(2, 3), (3, 5), (5, 4), (4, 2)] { triangles.extend([[0, a, b], [a, b + 4, b], [a, a + 4, b + 4], [1, b + 4, a + 4]]) }
                Solid { points, triangles, phase: r.f32() }
            }).collect()
        }
    }
}
fn wood_part(p: &mut Part, w: &Wood) -> Vec<[u32; 3]> {
    let color: HashMap<[u32; 3], [f32; 4]> = w.points.iter().zip(&w.colors).map(|(p, c)| (p.to_array().map(f32::to_bits), *c)).collect();
    put(p, &w.points, &w.triangles, |q| color[&q.to_array().map(f32::to_bits)], |_, n, i| tone(1, 0.45 + 0.35 * n.z + 0.2 * ((i * 7 % 5) as f32 / 5.0 - 0.4)))
}

pub fn low(k: &Kind, h: f32, wish: &Wish) -> (Tree, Pictures) {
    let (mut k, seed) = (k.clone(), wish.seed);
    (k.masses, k.twigs, k.inner, k.strands.0) = ([0, 0], 0, 0, 0);
    if k.form == Form::Crown {
        // few large lumps with the outline of the many small ones
        let n = (k.clumps as f32 / 4.0).round().clamp(3.0, 7.0);
        k.clump = k.wide.min((k.crown[1] - k.crown[0]) / 1.6) * 0.98 / n.powf(0.2);
        k.clumps = n as usize;
        k.limbs = k.limbs.min(3);
        k.low = k.low.max(-0.35);
        // no twigs: the wood ends inside the lumps and is strong there
        k.tip = k.tip.max(k.trunk * 0.3);
    } else if k.form == Form::Whorls {
        (k.limbs, k.clumps) = (k.limbs.min(5), k.clumps.min(3));
    }
    k.trunk *= 1.3;
    let sk = grow(&k, h, seed, wish.bend);
    let sway = Sway::of(&sk);
    let room = |most: usize, cut: usize| most - if k.bare { 0 } else { crown(&k, &sk, cut, seed).iter().map(|s| s.triangles.len()).sum::<usize>().min(most) };
    let near_wood = within(&sk, &Fine { sides: [6, 4, 3, 3], pieces: [4, 2, 2, 1] }, &k, seed, room(1500, 1));
    let middle_wood = within(&sk, &Fine { sides: [4, 3, 0, 0], pieces: [2, 1, 0, 0] }, &k, seed, room(500, 0));
    let mut p = Part::default();
    let mut near = wood_part(&mut p, &near_wood);
    let mut middle = wood_part(&mut p, &middle_wood);
    let mut closed = (near_wood.points, near_wood.triangles);
    let leaves = |mid: Vec3, n: Vec3, i: usize, low: f32, high: f32| tone(0, if k.bare { 0.0 } else { 0.3 + 0.32 * n.z + 0.25 * (mid.z - low) / (high - low).max(0.01) + 0.16 * ((i * 11 % 7) as f32 / 7.0 - 0.4) });
    for (list, cut) in [(&mut near, 1), (&mut middle, 0)] {
        if k.bare { break }
        for s in crown(&k, &sk, cut, seed) {
            let (low, high) = s.points.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.z), b.max(p.z)));
            let color = |q: Vec3| { let [whole, _, own] = sway.at(&sk, 0, sk.limbs[0].length(), q.z); [whole, s.phase, own + 0.25 * (q.z / h).clamp(0.0, 1.0), 1.0] };
            list.extend(put(&mut p, &s.points, &s.triangles, color, |mid, n, i| leaves(mid, n, i, low, high)));
            if cut == 1 { let base = closed.0.len() as u32; closed.0.extend(&s.points); closed.1.extend(s.triangles.iter().map(|t| t.map(|i| i + base))) }
        }
    }
    // far away: one lump on a post
    let b = Aabb::from_points(&p.points.iter().filter(|q| q.z > k.clear * h).copied().collect::<Vec<_>>());
    let (c, e) = (b.center(), b.size() / 2.0);
    let color = |q: Vec3| [(q.z / h).clamp(0.0, 1.0).powf(1.7), 0.0, 0.0, 1.0];
    let mut far = vec![];
    let r = k.trunk * h;
    let post: Vec<Vec3> = [-0.03 * h, c.z].iter().flat_map(|z| (0..3).map(move |j| { let a = j as f32 * TAU / 3.0; vec3(a.cos() * r, a.sin() * r, *z) })).collect();
    far.extend(put(&mut p, &post, &[[0, 1, 4], [0, 4, 3], [1, 2, 5], [1, 5, 4], [2, 0, 3], [2, 3, 5]], color, |_, _, _| tone(1, 0.5)));
    if !k.bare {
        let shape: Vec<Vec3> = [vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(-1.0, 0.0, 0.0), vec3(0.0, -1.0, 0.0), Vec3::Z, -Vec3::Z].iter().map(|d| c + *d * e * if k.form == Form::Whorls && d.z == 0.0 { vec3(1.0, 1.0, 1.0) } else { Vec3::splat(1.12) } - if k.form == Form::Whorls && d.z == 0.0 { Vec3::Z * e.z * 0.75 } else { Vec3::ZERO }).collect();
        far.extend(put(&mut p, &shape, &[[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4], [1, 0, 5], [2, 1, 5], [3, 2, 5], [0, 3, 5]], color, |mid, n, i| leaves(mid, n, i, b.min.z, b.max.z)));
    }
    (p.near, p.middle, p.far) = (near, middle, far);

    let mut picture = Picture::new(TONES * 8, 16);
    let bright = |c: Vec3, t: f32| c * lerp(0.72, 1.22, t);
    for y in 0..16 { for x in 0..TONES * 8 {
        let t = (x / 8) as f32 / (TONES - 1) as f32;
        let c = if y < 8 {
            let own: Vec<Vec3> = k.leaf.autumn.iter().map(|c| hex(c)).collect();
            if own.is_empty() { bright(hex(&k.leaf.bottom).lerp(hex(&k.leaf.top), t), t) } else { bright(own[x / 8 % own.len()], 0.35 + 0.5 * t) }
        } else { bright(hex(&k.bark.furrow).lerp(hex(&k.bark.crest), 0.35 + 0.65 * t), t) };
        picture.color[y * TONES * 8 + x] = c.extend(1.0);
    } }
    let orm: Vec<u8> = (0..TONES * 8 * 16).flat_map(|_| [255u8, 225, 0]).collect();
    let skin = Skin { picture, orm: png(image::RgbImage::from_raw(TONES as u32 * 8, 16, orm).unwrap().into()) };
    let trunk = &sk.limbs[0];
    let free = (k.clear * h).max(1.6).min(h);
    let tree = Tree { kind: wish.kind.clone(), height: h, trunk: (!k.soft).then(|| (trunk.radius(0.05 * h + free * 0.4) * 1.15, free)), bark_name: bark_name(wish), moss: 0.0, snow: wish.snow, steps: steps(h), wood: p, leaves: Part::default(), closed, skeleton: Some(sk) };
    (tree, Pictures { leaves: None, bark: skin.picture, bark_orm: skin.orm })
}
