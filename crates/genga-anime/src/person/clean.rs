use super::{Features, Soup, Tri, View, find::pieces, join::{color, islands}, view::{lab, texel}};
use image::{Rgba, RgbaImage};
use genga_core::*;
use genga_geo::bvh::MeshBvh;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// A place on the picture of a head: pixel, place in the world, direction of the surface.
pub(super) struct Texel(pub(super) u32, pub(super) u32, pub(super) Vec3, pub(super) Vec3);
/// A mark on the skin, seen from one side.
struct Spot {
    view: usize,
    list: Vec<usize>,
    at: Vec3,
    size: f32,
    light: f32,
    /// how much it differs from the skin around it
    contrast: f32,
    /// a faint line across the nose
    line: bool,
}

/// Takes small marks off the skin of a head that pictures bring along: light or dark specks without a partner on the
/// other side, and faint lines across the nose where the shape has no crease. Freckles, a beard and everything near
/// eyes, brows and lips stay. Gives the number of marks.
pub fn clean(m: &Mesh, to: Affine3A, pic: &mut RgbaImage, f: &Features, from: f32) -> usize {
    let s = Soup::new(m, to);
    let a = f.eyes[0].center().distance(f.eyes[1].center());
    let (eye, lips) = ((f.eyes[0].center() + f.eyes[1].center()) * 0.5, f.mouth[f.mouth.len() / 2]);
    let front = s.p.iter().filter(|p| (p.z - eye.y).abs() < 0.5 * a && (p.x - eye.x).abs() < 0.3 * a).map(|p| p.y).fold(f32::MAX, f32::min);
    if !(a > 1e-4) || !front.is_finite() {
        return 0;
    }
    let middle = vec3(eye.x, front + 1.2 * a, 0.0);
    let turns = [0.0f32, 65.0, -65.0].map(|t| Quat::from_rotation_z(t.to_radians()));
    let from = from.max(lips.y - 2.2 * a);
    let views: Vec<View> = turns.iter().map(|q| { let mut t = s.clone(); t.p.iter_mut().for_each(|p| *p = middle + *q * (*p - middle)); View::new(&t, pic, from, 700) }).collect();
    let calm: Vec<Vec<Vec3>> = views.iter().map(|v| median(v, (0.055 * a / v.px).ceil() as usize)).collect();

    // the neck lies in the shade of the chin
    let mut neck: Vec<Vec3> = (0..views[0].w * views[0].h).filter(|i| views[0].y[*i].is_finite()).filter(|i| { let q = views[0].place((i % views[0].w) as f32, (i / views[0].w) as f32); (q.x - eye.x).abs() < 0.3 * a && (0.75..1.1).contains(&((lips.y - q.y) / a)) }).map(|i| calm[0][i]).collect();
    neck.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
    let neck = neck.get(neck.len() / 2).copied().filter(|n| { let d = (*n - f.skin).abs(); d.x < 45.0 && d.y + d.z < 40.0 }).unwrap_or(f.skin);
    let mut spots: Vec<Spot> = vec![];
    for (k, (v, calm)) in views.iter().zip(&calm).enumerate() {
        let back = turns[k].inverse();
        let place = |i: usize| { let q = v.place((i % v.w) as f32, (i / v.w) as f32); middle + back * (vec3(q.x, v.y[i], q.y) - middle) };
        let marked: Vec<bool> = (0..v.w * v.h).into_par_iter().map(|i| {
            if v.y[i].is_infinite() {
                return false;
            }
            let c = calm[i];
            let d = v.lab[i] - c;
            let skin = [f.skin, neck].iter().any(|s| { let e = (c - *s).abs(); e.x < 34.0 && e.y + e.z < 36.0 });
            if !skin || 0.6 * d.x.abs() + d.y.abs() + d.z.abs() < 3.5 {
                return false;
            }
            let p = place(i);
            let q = vec2(p.x, p.z);
            p.y > middle.y || !f.eyes.iter().any(|e| { let t = e.local(q); e.outside(q) < 0.22 * e.width() || t.y > 0.0 && t.y < 0.95 * e.width() && t.x > -0.35 && t.x < 1.5 }) && f.mouth.iter().all(|m| m.distance(q) > 0.15 * a)
        }).collect();
        let deep = |i: usize| {
            let n = (0.05 * a / v.px).ceil() as usize;
            let (x, y) = (i % v.w, i / v.w);
            let sides = [i - n.min(x), i + n.min(v.w - 1 - x), i - n.min(y) * v.w, i + n.min(v.h - 1 - y) * v.w];
            v.y[i] - sides.iter().map(|j| v.y[*j]).sum::<f32>() * 0.25
        };
        for list in pieces(&marked, v.w) {
            if (list.len() as f32) * v.px * v.px < (0.012 * a).powi(2) {
                continue;
            }
            let mut b = Aabb::EMPTY;
            list.iter().for_each(|i| b.add(vec3((i % v.w) as f32, (i / v.w) as f32, 0.0) * v.px));
            let n = list.len() as f32;
            let at = list.iter().map(|i| place(*i)).sum::<Vec3>() / n;
            let light = list.iter().map(|i| v.lab[*i].x - calm[*i].x).sum::<f32>() / n;
            let contrast = list.iter().map(|i| { let d = (v.lab[*i] - calm[*i]).abs(); 0.6 * d.x + d.y + d.z }).sum::<f32>() / n;
            let nose = k == 0 && (at.x - eye.x).abs() < 0.32 * a && at.z < eye.y + 0.25 * a && at.z > lips.y + 0.24 * a;
            let crease = list.iter().map(|i| deep(*i)).filter(|d| d.is_finite()).sum::<f32>() / n > 0.004 * a;
            spots.push(Spot { view: k, size: b.size().max_element(), at, light, contrast, line: nose && !crease && light.abs() < 13.0, list });
        }
    }
    let keep: Vec<bool> = spots.iter().map(|o| {
        if o.line {
            return true;
        }
        let other = vec3(2.0 * eye.x - o.at.x, o.at.y, o.at.z);
        let near = |p: Vec3, d: f32| spots.iter().filter(move |q| !q.line && q.at.distance(p) < d);
        let partner = (o.at.x - eye.x).abs() > 0.05 * a && near(other, 0.10 * a).any(|q| q.light * o.light > 0.0 && q.size < 3.0 * o.size && o.size < 3.0 * q.size);
        // freckles and a beard are many alike
        let alike = near(o.at, 0.45 * a).filter(|q| q.view == o.view && q.light * o.light > 0.0 && (0.4..2.5).contains(&(q.size / o.size)) && q.contrast > 0.5 * o.contrast).count();
        o.size < 0.17 * a && !partner && alike <= 5
    }).collect();
    let mut much: Vec<Vec<f32>> = views.iter().map(|v| vec![0.0; v.w * v.h]).collect();
    let mut count = 0;
    for (i, o) in spots.iter().enumerate().filter(|x| keep[x.0]) {
        // two views may show the same one
        count += !spots[..i].iter().zip(&keep).any(|(q, k)| *k && q.view != o.view && q.at.distance(o.at) < 0.06 * a + 0.5 * o.size.max(q.size)) as usize;
        let v = &views[o.view];
        let n = (0.012 * a / v.px).ceil() as i32;
        for i in &o.list {
            let (x, y) = ((i % v.w) as i32, (i / v.w) as i32);
            for (dx, dy) in (-n..=n).flat_map(|y| (-n..=n).map(move |x| (x, y))) {
                let (x, y) = (x + dx, y + dy);
                if x >= 0 && y >= 0 && (x as usize) < v.w && (y as usize) < v.h {
                    let k = &mut much[o.view][y as usize * v.w + x as usize];
                    *k = k.max(1.0 - 0.7 * (vec2(dx as f32, dy as f32).length() / n as f32 - 0.4).clamp(0.0, 1.0));
                }
            }
        }
    }
    if count == 0 {
        return 0;
    }
    let old = pic.clone();
    for Texel(x, y, p, n) in texels(&s, pic, from) {
        let mut best = (0.3f32, None);
        for (k, v) in views.iter().enumerate() {
            let (q, n) = (middle + turns[k] * (p - middle), turns[k] * n);
            let Some(i) = v.index(vec2(q.x, q.z)) else { continue };
            if -n.y > best.0 && (v.y[i] - q.y).abs() < 0.04 * a {
                best = (-n.y, Some((much[k][i], v, k, i)));
            }
        }
        if let (_, Some((w, _, k, i))) = best && w > 0.0 {
            let c = Vec3::from(old.get_pixel(x, y).0[..3].iter().map(|v| *v as f32).collect::<Vec<_>>().try_into().unwrap_or([0.0; 3]));
            let [r, g, b] = c.lerp(from_lab(calm[k][i]), w).to_array().map(|v| v.round().clamp(0.0, 255.0) as u8);
            pic.put_pixel(x, y, Rgba([r, g, b, old.get_pixel(x, y).0[3]]));
        }
    }
    count
}
/// Skin takes the light as its shape has it: in the normal map of a generated head are the edges of the faces it had
/// before, most of all around the nose. Hair, brows and clothes keep theirs. `normal`: that map, `pic`: the colours.
pub fn calm(m: &Mesh, to: Affine3A, normal: &mut RgbaImage, pic: &RgbaImage, f: &Features, from: f32) {
    let a = f.eyes[0].center().distance(f.eyes[1].center());
    let from = from.max(f.mouth[f.mouth.len() / 2].y - 2.2 * a);
    let (w, h) = (normal.width() as f32, normal.height() as f32);
    for Texel(x, y, ..) in texels(&Soup::new(m, to), normal, from) {
        let c = lab(texel(pic, vec2((x as f32 + 0.5) / w, 1.0 - (y as f32 + 0.5) / h)));
        let k = 1.0 - smoothstep(24.0, 38.0, (c - f.skin).abs().dot(vec3(0.5, 1.0, 1.0)));
        normal.get_pixel_mut(x, y).0.iter_mut().zip([128.0, 128.0, 255.0]).for_each(|(c, flat)| *c = lerp(*c as f32, flat, k).round() as u8);
    }
}
/// Takes away what is painted in a wrong place beside the hands: where an arm hangs close to the hip, a generator often
/// paints hand and cuff on the trousers too, and the trousers on the cuff. Such a patch has a hard edge and is on one
/// side of the body only; it gets the colours of the other side. `s`: the body without these hands. Gives the number of
/// patches.
pub fn stray(s: &Soup, pic: &mut RgbaImage, wrists: &[Vec3]) -> Result<usize> {
    let tall = Aabb::from_points(s.p.iter()).size().z;
    let corners = |f: &Tri| f.v.map(|v| s.p[v as usize]);
    let mids: Vec<Vec3> = s.f.iter().map(|f| corners(f).iter().sum::<Vec3>() / 3.0).collect();
    let near: Vec<usize> = (0..s.f.len()).filter(|i| wrists.iter().any(|w| w.distance(mids[*i]) < 0.12 * tall)).collect();
    if near.is_empty() || !(tall > 1e-3) {
        return Ok(0);
    }
    let floor = s.p.iter().map(|p| p.z).fold(f32::MAX, f32::min);
    let mut wide: Vec<f32> = mids.iter().filter(|m| (0.55..0.75).contains(&((m.z - floor) / tall))).map(|m| m.x).collect();
    wide.sort_unstable_by(f32::total_cmp);
    let Some(k) = wide.len().checked_sub(1) else { return Ok(0) };
    let middle = wide[k / 100] + wide[k - k / 100];
    let across = |p: Vec3| p.with_x(middle - p.x);
    let normal = |f: &Tri| { let [a, b, c] = corners(f); (b - a).cross(c - a) };
    let differ = |a: Vec3, b: Vec3| (a - b).abs().dot(vec3(0.45, 1.0, 1.0));
    let paint: Vec<Vec3> = s.f.par_iter().map(|f| color(f, pic)).collect();
    let tree = MeshBvh::new(&s.mesh(Affine3A::IDENTITY)?);
    // colours that the other side does not have at this place
    let odd: Vec<usize> = near.par_iter().copied().filter(|i| {
        let n = normal(&s.f[*i]).normalize_or_zero();
        let n = n.with_x(-n.x);
        let mut best = f32::MAX;
        tree.within(across(mids[*i]), 0.03 * tall, |g| if normal(&s.f[g as usize]).normalize_or_zero().dot(n) > 0.2 { best = best.min(differ(paint[g as usize], paint[*i])) });
        best > 22.0 && best < f32::MAX
    }).collect();
    let list: Vec<Tri> = odd.iter().map(|i| s.f[*i]).collect();
    let mut group: HashMap<usize, u32> = odd.iter().copied().zip(islands(&list, s.p.len())).collect();
    // of both sides the one with the hard edge is wrong
    let mut sides: HashMap<[u32; 2], Vec<usize>> = HashMap::new();
    for (i, f) in s.f.iter().enumerate() {
        (0..3).for_each(|k| { let (a, b) = (f.v[k], f.v[(k + 1) % 3]); sides.entry([a.min(b), a.max(b)]).or_default().push(i) });
    }
    let mut edge: HashMap<u32, (f32, f32, f32)> = HashMap::new();
    for i in &odd {
        let f = &s.f[*i];
        let e = edge.entry(group[i]).or_default();
        e.2 += normal(f).length() * 0.5;
        for k in 0..3 {
            let (a, b) = (f.v[k], f.v[(k + 1) % 3]);
            let l = s.p[a as usize].distance(s.p[b as usize]);
            for o in sides[&[a.min(b), a.max(b)]].iter().filter(|o| !group.contains_key(o)) {
                (e.0, e.1) = (e.0 + l * differ(paint[*i], paint[*o]), e.1 + l);
            }
        }
    }
    edge.retain(|_, e| e.2 > 6e-5 * tall * tall && e.0 > 18.0 * e.1);
    group.retain(|_, g| edge.contains_key(g));
    if group.is_empty() {
        return Ok(0);
    }
    let some = |keep: &dyn Fn(usize) -> bool| Soup { f: (0..s.f.len()).filter(|i| keep(*i)).map(|i| s.f[i]).collect(), ..s.clone() };
    let wrong = MeshBvh::new(&some(&|i| group.contains_key(&i)).mesh(Affine3A::IDENTITY)?);
    let reach = 0.03 * tall;
    let old = pic.clone();
    let rgb = |c: [u8; 3]| Vec3::from(c.map(f32::from));
    let new: Vec<(u32, u32, Vec3)> = texels(&some(&|i| wrong.nearest(mids[i], 3.0 * reach).is_some()), &old, f32::MIN).par_iter().filter_map(|Texel(x, y, p, n)| {
        let w = 1.0 - smoothstep(0.4 * reach, reach, wrong.nearest(*p, reach)?.distance);
        let hit = tree.nearest(across(*p), 2.0 * reach).filter(|h| h.normal.dot(n.with_x(-n.x)) > 0.0 && !group.contains_key(&(h.face as usize)))?;
        let f = &s.f[hit.face as usize];
        let [a, b, c] = corners(f);
        let all = (b - a).cross(c - a);
        let k = [(b - hit.position).cross(c - hit.position), (c - hit.position).cross(a - hit.position), (a - hit.position).cross(b - hit.position)].map(|v| v.dot(all) / all.length_squared().max(1e-20));
        let to = texel(&old, f.uv[0] * k[0] + f.uv[1] * k[1] + f.uv[2] * k[2]);
        let from = old.get_pixel(*x, *y).0;
        let from = [from[0], from[1], from[2]];
        let w = w * smoothstep(8.0, 20.0, differ(lab(from), lab(to)));
        (w > 0.0).then(|| (*x, *y, rgb(from).lerp(rgb(to), w)))
    }).collect();
    for (x, y, c) in new {
        let c = c.to_array().map(|v| v.round() as u8);
        pic.get_pixel_mut(x, y).0[..3].copy_from_slice(&c);
    }
    Ok(edge.len())
}
/// Skin that the generator has painted on the clothes behind the neck: small spots in the colour of the face within
/// `reach` of `mid`, with cloth all around and none on the other side. They take the colours around them. Gives how many.
pub fn spill(s: &Soup, pic: &mut RgbaImage, skin: Vec3, mid: Vec3, reach: f32) -> Result<usize> {
    let corners = |f: &Tri| f.v.map(|v| s.p[v as usize]);
    let mids: Vec<Vec3> = s.f.iter().map(|f| corners(f).iter().sum::<Vec3>() / 3.0).collect();
    let normal = |f: &Tri| { let [a, b, c] = corners(f); (b - a).cross(c - a) };
    let differ = |a: Vec3, b: Vec3| (a - b).abs().dot(vec3(0.45, 1.0, 1.0));
    let paint: Vec<Vec3> = s.f.par_iter().map(|f| color(f, pic)).collect();
    let near: Vec<bool> = mids.iter().map(|m| m.distance(mid) < reach && m.y > mid.y - 0.25 * reach).collect();
    let mut cloth: Vec<Vec3> = (0..s.f.len()).filter(|i| near[*i] && differ(paint[*i], skin) > 30.0).map(|i| paint[i]).collect();
    cloth.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
    let Some(cloth) = cloth.get(cloth.len() / 2).copied().filter(|_| cloth.len() > 30) else { return Ok(0) };
    let is_skin: Vec<bool> = paint.iter().map(|c| differ(*c, skin) < 0.9 * differ(*c, cloth)).collect();
    let list: Vec<usize> = (0..s.f.len()).filter(|i| is_skin[*i]).collect();
    let group = islands(&list.iter().map(|i| s.f[*i]).collect::<Vec<_>>(), s.p.len());
    let tree = MeshBvh::new(&s.mesh(Affine3A::IDENTITY)?);
    // area of a spot; one that goes on elsewhere, or is there on both sides, is skin
    let mut spots: HashMap<u32, f32> = HashMap::new();
    for (i, g) in list.iter().zip(&group) {
        let m = mids[*i];
        let twin = tree.nearest(m.with_x(2.0 * mid.x - m.x), 0.1 * reach).is_some_and(|h| is_skin[h.face as usize]);
        *spots.entry(*g).or_default() += if near[*i] && !twin { normal(&s.f[*i]).length() * 0.5 } else { f32::MAX };
    }
    spots.retain(|_, area| (0.002..0.12).contains(&(*area / (reach * reach))));
    let wrong: HashSet<usize> = list.iter().zip(&group).filter(|(_, g)| spots.contains_key(g)).map(|(i, _)| *i).collect();
    if wrong.is_empty() {
        return Ok(0);
    }
    let some = |keep: &dyn Fn(usize) -> bool| Soup { f: (0..s.f.len()).filter(|i| keep(*i)).map(|i| s.f[i]).collect(), ..s.clone() };
    let spot = MeshBvh::new(&some(&|i| wrong.contains(&i)).mesh(Affine3A::IDENTITY)?);
    let (old, soft) = (pic.clone(), 0.12 * reach);
    let rgb = |c: [u8; 3]| Vec3::from(c.map(f32::from));
    // the cloth around the spots, beyond their soft edge
    let ring: Vec<(Vec3, Vec3, Vec3)> = (0..s.f.len()).filter(|i| near[*i] && !is_skin[*i] && spot.nearest(mids[*i], 4.0 * soft).is_some_and(|h| h.distance > 0.8 * soft)).map(|i| {
        let u = s.f[i].uv;
        (mids[i], normal(&s.f[i]).normalize_or_zero(), rgb(texel(&old, (u[0] + u[1] + u[2]) / 3.0)))
    }).collect();
    let new: Vec<(u32, u32, Vec3)> = texels(&some(&|i| near[i] && spot.nearest(mids[i], 3.0 * soft).is_some()), &old, f32::MIN).par_iter().filter_map(|Texel(x, y, p, n)| {
        let w = 1.0 - smoothstep(0.4 * soft, soft, spot.nearest(*p, soft)?.distance);
        let (sum, all) = ring.iter().filter(|r| r.1.dot(*n) > 0.2).fold((Vec3::ZERO, 0.0f32), |(sum, all), r| { let w = 1.0 / (r.0.distance_squared(*p) + 0.01 * soft * soft).powi(2); (sum + r.2 * w, all + w) });
        let to = sum / (all > 0.0).then_some(all)?;
        let from = old.get_pixel(*x, *y).0;
        let from = [from[0], from[1], from[2]];
        let w = w * smoothstep(5.0, 14.0, differ(lab(from), lab(to.to_array().map(|v| v as u8))));
        (w > 0.0).then(|| (*x, *y, rgb(from).lerp(to, w)))
    }).collect();
    for (x, y, c) in new {
        let c = c.to_array().map(|v| v.round() as u8);
        pic.get_pixel_mut(x, y).0[..3].copy_from_slice(&c);
    }
    Ok(spots.len())
}
pub(super) fn from_lab(c: Vec3) -> Vec3 {
    let f = |v: f32| if v > 0.206_897 { v.powi(3) } else { (v - 16.0 / 116.0) / 7.787 };
    let y = (c.x + 16.0) / 116.0;
    let (x, y, z) = (0.9505 * f(y + c.y / 500.0), f(y), 1.089 * f(y - c.z / 200.0));
    vec3(3.2406 * x - 1.5372 * y - 0.4986 * z, -0.9689 * x + 1.8758 * y + 0.0415 * z, 0.0557 * x - 0.2040 * y + 1.0570 * z)
        .to_array()
        .map(|v| (if v > 0.0031308 { 1.055 * v.powf(1.0 / 2.4) - 0.055 } else { 12.92 * v }) * 255.0)
        .into()
}
/// The picture without what is smaller than `n` pixels: the middle value along rows, then along columns.
fn median(v: &View, n: usize) -> Vec<Vec3> {
    let mid = |list: &mut Vec<f32>| { if list.is_empty() { return f32::NAN } let k = list.len() / 2; *list.select_nth_unstable_by(k, f32::total_cmp).1 };
    let pass = |src: &[Vec3], row: bool| -> Vec<Vec3> {
        (0..v.w * v.h).into_par_iter().with_min_len(1024).map_init(|| [vec![], vec![], vec![]], |lists, i| {
            if v.y[i].is_infinite() {
                return src[i];
            }
            let (x, y) = (i % v.w, i / v.w);
            lists.iter_mut().for_each(|l| l.clear());
            let mut add = |j: usize| if (v.y[j] - v.y[i]).abs() < 40.0 * v.px { src[j].to_array().iter().zip(lists.iter_mut()).for_each(|(c, l)| l.push(*c)) };
            if row { (x.saturating_sub(n)..=(x + n).min(v.w - 1)).for_each(|x| add(y * v.w + x)) } else { (y.saturating_sub(n)..=(y + n).min(v.h - 1)).for_each(|y| add(y * v.w + x)) }
            Vec3::from([0, 1, 2].map(|k| mid(&mut lists[k])))
        }).collect()
    };
    pass(&pass(&v.lab, true), false)
}
/// Every pixel of the picture that lies on the model above `from`.
pub(super) fn texels(s: &Soup, pic: &RgbaImage, from: f32) -> Vec<Texel> {
    let (w, h) = (pic.width() as f32, pic.height() as f32);
    s.f.par_iter().filter(|f| f.v.iter().any(|v| s.p[*v as usize].z >= from)).flat_map_iter(|f| {
        let p = f.v.map(|v| s.p[v as usize]);
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        let q = f.uv.map(|u| vec2(u.x * w, (1.0 - u.y) * h));
        let area = (q[1] - q[0]).perp_dot(q[2] - q[0]);
        let (lo, hi) = (q[0].min(q[1]).min(q[2]) - 1.0, q[0].max(q[1]).max(q[2]) + 1.0);
        let ok = area.abs() > 1e-6 && lo.is_finite() && hi.is_finite();
        let (x0, x1, y0, y1) = if ok { (lo.x.max(0.0) as u32, hi.x.clamp(0.0, w - 1.0) as u32, lo.y.max(0.0) as u32, hi.y.clamp(0.0, h - 1.0) as u32) } else { (1, 0, 1, 0) };
        (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| (x, y))).filter_map(move |(x, y)| {
            let c = vec2(x as f32 + 0.5, y as f32 + 0.5);
            let k = [(q[1] - c).perp_dot(q[2] - c), (q[2] - c).perp_dot(q[0] - c), (q[0] - c).perp_dot(q[1] - c)].map(|v| v / area);
            // a pixel beyond the edge as well, or the old colour bleeds in
            let edge = 1.2 * (q[1] - q[0]).length().max((q[2] - q[1]).length()).max((q[0] - q[2]).length()) / area.abs();
            k.iter().all(|v| *v > -edge).then(|| Texel(x, y, p[0] * k[0] + p[1] * k[1] + p[2] * k[2], n))
        })
    }).collect()
}
#[test]
fn colours_come_back() {
    for c in [[236u8, 196, 176], [20, 40, 200], [0, 0, 0], [255, 255, 255]] {
        let b = from_lab(super::view::lab(c));
        assert!((b - Vec3::from(c.map(|v| v as f32))).abs().max_element() < 1.0, "{c:?} {b}");
    }
}
