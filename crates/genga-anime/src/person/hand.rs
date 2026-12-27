use super::{Soup, join::{Rim, color, islands, rims, sizes}, soup::Tri};
use crate::character::{lone_hand, spec::{Spec, Style}};
use image::{Rgba, RgbaImage};
use genga_core::*;
use genga_geo::bvh::MeshBvh;
use rayon::prelude::*;
use std::collections::HashMap;

/// A hand that was built and not generated, on the arm of a generated body.
pub struct Hand {
    /// as it should look: many faces, their UVs lie in `pic`
    pub look: Soup,
    /// as it goes into the model; without UVs
    pub low: Soup,
    pub pic: RgbaImage,
    /// bones: name, head, tail
    pub joints: Vec<(String, Vec3, Vec3)>,
    /// how much longer than usual, from the width of the old hand
    pub wide: f32,
}
/// tone and warmth of the skin in the picture of a hand; the last quarter are nails
const TONES: u32 = 64;

/// Takes a bare hand off a body (in metres, looking to -Y) and puts a built one with five fingers and bones
/// there. None = no bare hand on that side: gloves, paws and claws stay as they are.
/// `skin`: a typical colour (Lab) of the face or the neck.
pub fn hand(b: &mut Soup, pic: &RgbaImage, right: bool, skin: Vec3) -> Result<Option<Hand>> {
    let s = if right { -1.0 } else { 1.0 };
    let all = Aabb::from_points(b.p.iter());
    let (floor, tall) = (all.min.z, all.size().z);
    let mid_of = |b: &Soup, f: &Tri| (b.p[f.v[0] as usize] + b.p[f.v[1] as usize] + b.p[f.v[2] as usize]) / 3.0;
    let mids: Vec<Vec3> = b.f.iter().map(|f| mid_of(b, f)).collect();
    let paint: Vec<Vec3> = b.f.par_iter().map(|f| color(f, pic)).collect();
    let reach = |m: Vec3| m.z > floor + 0.24 * tall && m.z < floor + 0.66 * tall && m.x * s > 0.07 * tall;
    let first: Vec<f32> = mids.iter().zip(&paint).map(|(m, c)| if reach(*m) { let d = *c - skin; (1.0 - (vec2(d.y, d.z).length() + 0.12 * d.x.abs()) / 14.0).clamp(-1.0, 1.0) } else { -1.0 }).collect();
    let value = b.even(&first);
    let bare: Vec<usize> = (0..b.f.len()).filter(|i| b.f[*i].v.iter().map(|v| value[*v as usize]).sum::<f32>() > 0.0 && reach(mids[*i])).collect();
    let list: Vec<Tri> = bare.iter().map(|i| b.f[*i]).collect();
    let group = islands(&list, b.p.len());
    let Some((best, n)) = sizes(&group).into_iter().max_by_key(|g| (g.1, g.0)) else { return Ok(None) };
    let own: Vec<usize> = bare.iter().zip(&group).filter(|(_, g)| **g == best).map(|(i, _)| *i).collect();
    let span = Aabb::from_points(own.iter().map(|i| mids[*i]).collect::<Vec<_>>().iter());
    if n < 24 || span.size().z < 0.035 * tall {
        return Ok(None);
    }
    // the edge to the sleeve, the way of the arm there
    let list: Vec<Tri> = own.iter().map(|i| b.f[*i]).collect();
    let Some(rim) = rims(&list).into_iter().max_by(|a, c| {
        let long = |r: &Rim| (0..r.len()).map(|i| b.p[r[i].0 as usize].distance(b.p[r[(i + 1) % r.len()].0 as usize])).sum::<f32>();
        long(a).total_cmp(&long(c))
    }) else { return Ok(None) };
    let cuff = rim.iter().map(|r| b.p[r.0 as usize]).sum::<Vec3>() / rim.len() as f32;
    let area = |f: &Tri| { let [x, y, z] = f.v.map(|v| b.p[v as usize]); (y - x).cross(z - x).length() };
    let total: f32 = list.iter().map(area).sum();
    let center = own.iter().zip(&list).map(|(i, f)| mids[*i] * area(f)).sum::<Vec3>() / total.max(1e-9);
    if span.size().z > 0.17 * tall {
        return Err(Error::invalid(format!("the {} arm is bare up to the elbow; hands are only put into sleeves that reach the wrist so far", if right { "right" } else { "left" })));
    }
    let mut d = (center - cuff).normalize_or(Vec3::NEG_Z);
    // the sleeve above says it better than a crooked hand
    let above: Vec<Vec3> = mids.iter().filter(|m| { let q = **m - cuff; let h = -q.dot(d); h > 0.02 * tall && h < 0.09 * tall && (q + d * h).length() < 0.055 * tall }).copied().collect();
    if above.len() > 20 {
        let a = above.iter().sum::<Vec3>() / above.len() as f32;
        d = ((cuff - a).normalize_or(d) + d).normalize_or(d);
    }

    // everything beyond the edge that hangs together with the hand goes
    let mut depth: Vec<f32> = rim.iter().map(|r| (b.p[r.0 as usize] - cuff).dot(d)).collect();
    depth.sort_unstable_by(f32::total_cmp);
    let end = depth[depth.len() * 3 / 4];
    let mut at: HashMap<u32, Vec<usize>> = HashMap::new();
    b.f.iter().enumerate().for_each(|(i, f)| f.v.iter().for_each(|v| at.entry(*v).or_default().push(i)));
    let mut goes = vec![false; b.f.len()];
    let mut next = own.clone();
    own.iter().for_each(|i| goes[*i] = true);
    while let Some(i) = next.pop() {
        for j in b.f[i].v.iter().flat_map(|v| &at[v]) {
            let q = mids[*j] - cuff;
            if !goes[*j] && q.dot(d) > end + 0.008 * tall && q.reject_from(d).length() < 0.05 * tall {
                goes[*j] = true;
                next.push(*j);
            }
        }
    }
    let marks: Vec<f32> = goes.iter().zip(&mids).map(|(g, m)| if !*g { -0.6 } else if (*m - cuff).dot(d) > end { 0.6 } else { 0.35 }).collect();
    let mut tones: Vec<Vec3> = own.iter().map(|i| paint[*i]).collect();
    // width of the old hand across the arm, against that of a built one
    let mut span: Vec<f32> = own.iter().map(|i| (mids[*i] - cuff).reject_from(d).length()).collect();
    span.sort_unstable_by(f32::total_cmp);
    let old_wide = span[span.len() * 9 / 10] * 2.0;
    // the thin side of the old hand is that of the palm
    let out = (Vec3::X * s).reject_from(d).normalize_or(Vec3::NEG_Y);
    let side = d.cross(out);
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for (i, f) in own.iter().zip(&list) {
        let q = mids[*i] - center;
        let (x, y, a) = (q.dot(out), q.dot(side), area(f));
        (xx, xy, yy) = (xx + x * x * a, xy + x * y * a, yy + y * y * a);
    }
    let turn = 0.5 * (2.0 * xy).atan2(xx - yy) + std::f32::consts::FRAC_PI_2; // across the widest side
    let thin = out * turn.cos() + side * turn.sin();
    let thin = if thin.dot(out) < 0.0 { -thin } else { thin };
    let back = if thin.dot(out) > 0.5 { (thin + out).normalize() } else { out };

    let before = b.open();
    // a little into the cuff, where the picture has no skin any more
    let value = b.even(&marks).into_iter().map(|v| v + 0.25).collect();
    b.split_off(value);

    // the new hand, its axes brought to those of the arm
    let person = Spec { style: Some(Style::SemiReal), height: Some(1.7), ..Default::default() }.person()?;
    let (shape, mut joints) = lone_hand(&person, right);
    let length = shape.verts.iter().map(|v| v.p.x * s).fold(0.0, f32::max);
    let k0 = 0.104 * tall / length;
    // measured in the same way as the old one
    let mut span: Vec<f32> = shape.verts.iter().filter(|v| v.p.x * s > 0.0).map(|v| vec2(v.p.y, v.p.z).length()).collect();
    span.sort_unstable_by(f32::total_cmp);
    let wide = (old_wide / (span[span.len() * 9 / 10] * 2.0 * k0)).clamp(0.92, 1.15);
    let k = k0 * wide;
    let (x, z) = (d * s, back);
    let to = Affine3A::from_mat3_translation(Mat3::from_cols(x, z.cross(x), z) * Mat3::from_diagonal(Vec3::splat(k)), cuff - d * 0.010 * tall);
    let mut low = Soup::default();
    let ease = relax(&joints, s);
    for v in &shape.verts {
        let mut p = Vec3::ZERO;
        let mut w: Vec<VertWeight> = vec![];
        for (bone, a) in v.skin.0.iter().filter(|x| x.1 > 0.0) {
            let name = crate::character::BONES[*bone as usize];
            let j = joints.iter().position(|j| j.0 == name);
            p += j.map_or(v.p, |j| ease[j].transform_point3(v.p)) * *a;
            let group = low.group(name);
            w.push(VertWeight { group, weight: *a });
        }
        // the arm takes over behind the wrist
        let fade = smoothstep(-0.026, 0.002, v.p.x * s);
        w.iter_mut().for_each(|w| w.weight *= fade);
        w.retain(|w| w.weight > 0.0);
        low.vert(to.transform_point3(p), w);
    }
    for f in &shape.faces {
        let [a, b, c, e] = f.v;
        low.f.push(Tri { v: [a, b, c], uv: [Vec2::ZERO; 3], mat: 0 });
        if c != e {
            low.f.push(Tri { v: [a, c, e], uv: [Vec2::ZERO; 3], mat: 0 });
        }
    }
    for (j, m) in joints.iter_mut().zip(&ease) {
        (j.1, j.2) = (to.transform_point3(m.transform_point3(j.1)), to.transform_point3(m.transform_point3(j.2)));
    }
    let volume: f32 = low.f.iter().map(|f| { let [x, y, z] = f.v.map(|v| low.p[v as usize] - cuff); x.dot(y.cross(z)) }).sum();
    if volume < 0.0 {
        low.f.iter_mut().for_each(|f| f.v.swap(1, 2));
    }
    // sleeve and wrist meet
    let wrist = low.p[..28].iter().map(|p| (*p - cuff).reject_from(d).length()).fold(0.0, f32::max);
    for ring in b.new_rims(&before) {
        let m = ring.iter().map(|r| b.p[r.0 as usize]).sum::<Vec3>() / ring.len() as f32;
        if m.distance(cuff) < 0.12 * tall {
            b.turn_in(&ring, cuff, d, wrist * 0.95, 0.13 * tall);
        }
    }

    // colours: darker between the fingers, warmer at their ends, nails
    tones.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
    let mid = tones[tones.len() * 3 / 5];
    let tone = tones.iter().filter(|t| (t.x - mid.x).abs() < 12.0).fold((Vec3::ZERO, 0.0), |a, t| (a.0 + *t, a.1 + 1.0));
    let tone = tone.0 / f32::max(tone.1, 1.0);
    let mut look = low.clone();
    look.refine(|_| Some(0.0010 * tall));
    let tree = MeshBvh::new(&low.mesh(Affine3A::IDENTITY)?);
    let normals = look.normals();
    let rays: Vec<Vec3> = (0..24).map(|i| { let z = 1.0 - (i as f32 + 0.5) / 12.0; let a = i as f32 * 2.399_963; let r = (1.0 - z * z).sqrt(); vec3(r * a.cos(), r * a.sin(), z) }).collect();
    let uv: Vec<Vec2> = look.p.par_iter().zip(&normals).map(|(p, n)| {
        let (mut hit, mut all) = (0.0, 0.0);
        for r in &rays {
            let c = r.dot(*n);
            if c > 0.05 {
                all += c;
                hit += c * tree.ray(*p + *n * 0.0008 * tall, *r, 0.03 * tall).map_or(0.0, |h| 1.0 - h.distance / (0.03 * tall));
            }
        }
        let shade = 1.0 - hit / f32::max(all, 1e-6);
        let mut warm: f32 = 0.0;
        for (name, a, e) in &joints {
            let along = (*p - *a).dot(*e - *a) / a.distance_squared(*e);
            let off = (*p - a.lerp(*e, along)).length() / a.distance(*e);
            if name.contains("Distal") && off < 0.75 && along > -0.2 {
                warm = warm.max(0.45 * smoothstep(0.1, 1.0, along));
                let up = back;
                let q = *p - a.lerp(*e, along);
                let across = q.reject_from(up).length() / a.distance(*e);
                if !name.contains("Thumb") && n.dot(up) > 0.35 && across < 0.24 && along > 0.42 && along < 1.10 {
                    warm = 0.9;
                }
            }
        }
        vec2((0.5 + shade * (TONES - 1) as f32) / TONES as f32, (0.5 + warm * (TONES - 1) as f32) / TONES as f32)
    }).collect();
    look.f.iter_mut().for_each(|f| f.uv = f.v.map(|v| uv[v as usize]));
    let pic = RgbaImage::from_fn(TONES, TONES, |x, y| {
        let (shade, warm) = (x as f32 / (TONES - 1) as f32, 1.0 - y as f32 / (TONES - 1) as f32);
        let mut c = tone + vec3(3.0, 0.0, 0.0);
        if warm > 0.75 { c += vec3(7.0, 1.0, -5.0) } else { c += vec3(-3.0, 5.0, 0.5) * (warm / 0.45).min(1.0) }
        c.x -= 26.0 * (1.0 - shade).powf(1.3);
        c.y += 5.0 * (1.0 - shade);
        let [r, g, b] = unlab(c);
        Rgba([r, g, b, 255])
    });
    Ok(Some(Hand { look, low, pic, joints, wide }))
}
/// A hand at ease: how every bone moves with those before it.
fn relax(joints: &[(String, Vec3, Vec3)], s: f32) -> Vec<Affine3A> {
    let mut out: Vec<Affine3A> = vec![];
    for (i, (name, head, _)) in joints.iter().enumerate() {
        let finger = ["Index", "Middle", "Ring", "Little"].iter().position(|f| name.contains(f));
        let part = ["Proximal", "Intermediate", "Distal"].iter().position(|p| name.ends_with(p));
        let bend = match (finger, part) {
            (Some(f), Some(p)) => [11.0, 20.0, 12.0][p] + 2.5 * f as f32,
            (None, Some(_)) => 9.0,
            _ => 0.0,
        };
        // the first bone of a chain hangs on the hand, which stays
        let before = if name.ends_with("Intermediate") || name.ends_with("Distal") || name.contains("ThumbProximal") { out[i - 1] } else { Affine3A::IDENTITY };
        let turn = Quat::from_rotation_y(f32::to_radians(bend) * s);
        out.push(before * Affine3A::from_translation(*head) * Affine3A::from_quat(turn) * Affine3A::from_translation(-*head));
    }
    out
}
/// The sRGB colour of a colour in Lab.
fn unlab(c: Vec3) -> [u8; 3] {
    let y = (c.x + 16.0) / 116.0;
    let f = |v: f32| if v > 0.206_893 { v.powi(3) } else { (v - 16.0 / 116.0) / 7.787 };
    let q = vec3(0.9505 * f(y + c.y / 500.0), f(y), 1.089 * f(y - c.z / 200.0));
    let rgb = [vec3(3.2406, -1.5372, -0.4986), vec3(-0.9689, 1.8758, 0.0415), vec3(0.0557, -0.2040, 1.0570)].map(|r| r.dot(q).clamp(0.0, 1.0));
    rgb.map(|v| (if v > 0.003_130_8 { 1.055 * v.powf(1.0 / 2.4) - 0.055 } else { 12.92 * v } * 255.0).round() as u8)
}
