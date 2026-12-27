use super::{Soup, join::{color, islands, sizes}, soup::Tri};
use image::RgbaImage;
use genga_core::*;
use genga_geo::bvh::MeshBvh;
use std::collections::{HashMap, HashSet};

/// Hair that hangs free of the head: a pony tail, plaits, long strands.
pub struct Tail {
    /// from where it grows to its tip
    pub points: Vec<Vec3>,
    /// vertices of the mesh and how far along they are: 0 = where it grows, 1 = tip
    pub verts: Vec<(u32, f32)>,
    /// how thick it is, a radius in metres
    pub radius: f32,
}
/// Where `p` is nearest to a line: how far along it, 0..1, and how far away.
fn along(line: &[Vec3], p: Vec3) -> (f32, f32) {
    let long: f32 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
    let (mut best, mut before) = ((0.0, f32::MAX), 0.0);
    for w in line.windows(2) {
        let d = w[1] - w[0];
        let t = ((p - w[0]).dot(d) / d.length_squared().max(1e-12)).clamp(0.0, 1.0);
        let far = p.distance(w[0] + d * t);
        if far < best.1 {
            best = ((before + t * d.length()) / long.max(1e-9), far);
        }
        before += d.length();
    }
    best
}
/// The place at a part 0..1 of its length.
fn at(line: &[Vec3], t: f32) -> Vec3 {
    let mut left = t * line.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
    for w in line.windows(2) {
        let l = w[0].distance(w[1]);
        if left <= l {
            return w[0].lerp(w[1], left / l.max(1e-9));
        }
        left -= l;
    }
    line[line.len() - 1]
}

/// The picture of a head may end before its pony tail does. Such a tail gets the length that it has on the old body, in
/// uneven strands that run together, and lies on the clothes there. `h`: the head at its place, without loose vertices.
/// Gives how many tails grew.
pub(super) fn tips(h: &mut Soup, pic: &RgbaImage, eyes: [Vec3; 2], metal: Metal, (b, own): (&Soup, &RgbaImage)) -> Result<usize> {
    let found = tails(&h.mesh(Affine3A::IDENTITY)?, Affine3A::IDENTITY, pic, eyes, metal, 8);
    let colors: Vec<(Vec3, Vec3, f32)> = if found.is_empty() { vec![] } else {
        b.f.iter().map(|f| { let p = f.v.map(|v| b.p[v as usize]); ((p[0] + p[1] + p[2]) / 3.0, color(f, own), (p[1] - p[0]).cross(p[2] - p[0]).length()) }).collect()
    };
    let differ = |a: Vec3, b: Vec3| (a - b).abs().dot(vec3(0.45, 1.0, 1.0));
    let middle = |mut v: Vec<Vec3>| { v.sort_unstable_by(|a, b| a.x.total_cmp(&b.x)); v.get(v.len() / 2).copied() };
    let mut grown = 0;
    for t in found {
        let (line, n) = (&t.points, t.points.len());
        let (tip, dir) = (line[n - 1], (line[n - 1] - line[n - 3]).normalize_or(Vec3::NEG_Z));
        let wide = |from: f32, to: f32| { let mut v: Vec<f32> = t.verts.iter().filter(|v| v.1 >= from && v.1 <= to).map(|v| (h.p[v.0 as usize] - at(line, v.1)).reject_from(dir).length()).collect(); v.sort_unstable_by(f32::total_cmp); v.get(v.len() * 8 / 10).copied().unwrap_or(0.0) };
        let (thick, end) = (wide(0.5, 0.8), wide(0.93, 1.0));
        let blunt = end > 0.5 * thick;
        if dir.z > -0.5 || tip.y < (eyes[0].y + eyes[1].y) * 0.5 + 1.5 * eyes[0].distance(eyes[1]) {
            continue;
        }
        let is_in: HashSet<u32> = t.verts.iter().map(|v| v.0).collect();
        let Some(tone) = middle(h.f.iter().filter(|f| f.v.iter().all(|v| is_in.contains(v))).map(|f| color(f, pic)).collect()) else { continue };
        // what the old body has there, and the colour of its clothes around that
        let place = |q: Vec3| { let d = q - tip; (d.dot(dir), d.reject_from(dir).length()) };
        let around = colors.iter().filter(|c| { let (z, r) = place(c.0); z > -2.0 * thick && z < 5.0 * thick && r > 1.8 * thick && r < 5.0 * thick }).map(|c| c.1).collect();
        if middle(around).is_none_or(|c| differ(c, tone) < 26.0) {
            continue;
        }
        let mut more: Vec<(f32, f32)> = colors.iter().filter(|c| differ(c.1, tone) < 26.0).map(|c| (place(c.0), c.2)).filter(|((z, r), _)| *z > 0.0 && *z < 4.0 * thick && *r < 1.6 * thick).map(|((z, _), a)| (z, a)).collect();
        more.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let all: f32 = more.iter().map(|m| m.1).sum();
        let mut sum = 0.0;
        let long = match blunt {
            false => 0.0,
            true if all < 0.05 * thick * thick => 0.25 * thick,
            true => more.iter().find(|m| { sum += m.1; sum > 0.95 * all }).map_or(0.0, |m| m.0) + 0.1 * thick,
        };
        // how far back the clothes push it, from where it grows longer to its tip: rows down, columns across
        let clothes = b.f.iter().zip(&colors).filter(|(_, c)| differ(c.1, tone) >= 26.0).map(|(f, _)| *f).collect();
        let wall = MeshBvh::new(&Soup { f: clothes, ..b.clone() }.mesh(Affine3A::IDENTITY)?);
        const FROM: f32 = 0.45;
        const ROWS: usize = 16;
        const SIDE: usize = 9;
        let far = 20.0 * thick;
        let mid = |u: f32| at(line, lerp(FROM, 1.0, u)) + dir * long * u * u;
        let mut back = [[0.0f32; SIDE]; ROWS + 1];
        for (i, row) in back.iter_mut().enumerate() {
            let p = mid(i as f32 / ROWS as f32);
            for (k, x) in row.iter_mut().enumerate() {
                let o = p + vec3((k as f32 / (SIDE - 1) as f32 - 0.5) * 3.0 * thick, far, 0.0);
                *x = wall.ray(o, Vec3::NEG_Y, 1.5 * far).map_or(0.0, |h| (h.position.y + 0.12 * thick - p.y).clamp(0.0, 2.0 * thick));
            }
        }
        // it does not jump to the back where it begins, hangs down from the fold that holds it, and is even
        for i in (0..ROWS).rev() {
            for k in 0..SIDE {
                back[i][k] = back[i][k].max(back[i + 1][k] - 0.2 * thick).min(0.2 * thick * i as f32);
            }
        }
        for i in 1..=ROWS {
            for k in 0..SIDE {
                back[i][k] = back[i][k].max(back[i - 1][k] - 0.12 * thick);
            }
        }
        for _ in 0..3 {
            let old = back;
            for i in 1..=ROWS {
                for k in 0..SIDE {
                    let (a, b, l, r) = (old[i - 1][k], old[(i + 1).min(ROWS)][k], old[i][k.saturating_sub(1)], old[i][(k + 1).min(SIDE - 1)]);
                    back[i][k] = 0.4 * old[i][k] + 0.15 * (a + b + l + r);
                }
            }
        }
        if !blunt && back.iter().flatten().all(|b| *b == 0.0) {
            continue;
        }
        let verts: HashMap<u32, f32> = t.verts.iter().copied().collect();
        let was = h.p.clone();
        for (v, k) in verts.iter().filter(|v| *v.1 > FROM) {
            let u = (k - FROM) / (1.0 - FROM);
            let p = &mut h.p[*v as usize];
            let off = *p - at(line, *k);
            let turn = off.y.atan2(off.x);
            let strand = 0.78 + 0.14 * (5.0 * turn).sin() + 0.08 * (11.0 * turn + 1.0).sin();
            let off = off * lerp(1.0, if blunt { 0.28 } else { 1.0 }, smoothstep(0.3, 1.0, u));
            let q = at(line, *k) + dir * long * u * u * strand;
            let (r, c) = (u * ROWS as f32, ((off.x / (3.0 * thick) + 0.5).clamp(0.0, 1.0)) * (SIDE - 1) as f32);
            let (i, j) = ((r as usize).min(ROWS - 1), (c as usize).min(SIDE - 2));
            let (r, c) = (r - i as f32, c - j as f32);
            let push = lerp(lerp(back[i][j], back[i][j + 1], c), lerp(back[i + 1][j], back[i + 1][j + 1], c), r);
            *p = q + off + Vec3::Y * push;
        }
        // what held the end to something else would be drawn out to a thread
        let long = |p: &[Vec3], f: &Tri| (0..3).map(|k| p[f.v[k] as usize].distance(p[f.v[(k + 1) % 3] as usize])).fold(0.0, f32::max);
        let p = &h.p;
        h.f.retain(|f| f.v.iter().filter(|v| verts.get(v).is_some_and(|k| *k > FROM)).count() % 3 == 0 || long(p, f) < 1.15 * long(&was, f) + 0.1 * thick);
        // what the picture showed where it was cut is no hair
        let mid_of = |f: &Tri| f.v.iter().map(|v| h.p[*v as usize]).sum::<Vec3>() / 3.0;
        let (good, bad): (Vec<usize>, Vec<usize>) = (0..h.f.len()).filter(|i| h.f[*i].v.iter().all(|v| verts.get(v).is_some_and(|k| *k > FROM))).partition(|i| differ(color(&h.f[*i], pic), tone) < 26.0);
        for i in bad {
            let m = mid_of(&h.f[i]);
            if let Some(o) = good.iter().min_by(|x, y| mid_of(&h.f[**x]).distance_squared(m).total_cmp(&mid_of(&h.f[**y]).distance_squared(m))) {
                let o = h.f[*o];
                h.f[i].uv = [(o.uv[0] + o.uv[1] + o.uv[2]) / 3.0; 3];
                h.f[i].mat = o.mat;
            }
        }
        grown += 1;
    }
    Ok(grown)
}

/// Is there metal at this place of the picture of this material?
pub type Metal<'a> = &'a dyn Fn(u32, Vec2) -> bool;

/// Finds hair that can swing on a head: not under a helmet, not on a bald head. `eyes`: middle of both eyeballs in the world; `bones`: how many per tail.
/// The mesh is not changed; the numbers are those of its vertices.
pub fn tails(m: &Mesh, to: Affine3A, pic: &RgbaImage, eyes: [Vec3; 2], metal: Metal, bones: usize) -> Vec<Tail> {
    let s = Soup::new(m, to);
    let a = eyes[0].distance(eyes[1]);
    let mid = (eyes[0] + eyes[1]) * 0.5;
    if !(a > 1e-4) {
        return vec![];
    }
    let mid_of = |f: &Tri| (s.p[f.v[0] as usize] + s.p[f.v[1] as usize] + s.p[f.v[2] as usize]) / 3.0;
    // the skull by the measures of a face: as wide as the head at the height of the eyes, behind them
    let mut wide: Vec<f32> = s.p.iter().filter(|p| (p.z - mid.z).abs() < 0.25 * a && (p.x - mid.x).abs() < 1.8 * a && p.y > mid.y + 0.25 * a && p.y < mid.y + 2.0 * a).map(|p| (p.x - mid.x).abs()).collect();
    wide.sort_unstable_by(f32::total_cmp);
    let rx = wide.get(wide.len() * 7 / 10).copied().unwrap_or(1.1 * a).clamp(0.9 * a, 1.35 * a);
    let r = vec3(rx, 1.20 * rx, 1.25 * rx);
    let c = vec3(mid.x, mid.y + r.y * 0.86, mid.z + 0.30 * a);
    let out = |p: Vec3| ((p - c) / r).length();
    // the colour of the hair: what covers the skull at the back and on top
    let cover: Vec<usize> = (0..s.f.len()).filter(|i| { let q = mid_of(&s.f[*i]); q.z > c.z - 0.2 * a && q.y > c.y - 0.2 * a && out(q) < 1.35 }).collect();
    // armour, by its look or by its mark
    let stiff: Vec<bool> = s.groups.iter().map(|g| g.starts_with("stiff.")).collect();
    let hard: Vec<bool> = s.f.iter().map(|f| metal(f.mat, (f.uv[0] + f.uv[1] + f.uv[2]) / 3.0) || f.v.iter().all(|v| s.w[*v as usize].iter().any(|w| stiff.get(w.group as usize) == Some(&true) && w.weight > 0.5))).collect();
    if cover.len() < 20 || cover.iter().filter(|i| hard[**i]).count() * 3 > cover.len() {
        return vec![];
    }
    let sorted = |mut v: Vec<Vec3>| { v.sort_unstable_by(|a, b| a.x.total_cmp(&b.x)); v };
    let tones = sorted(cover.iter().map(|i| color(&s.f[*i], pic)).collect());
    let tone = { let k = &tones[tones.len() / 4..tones.len() * 3 / 4]; k.iter().sum::<Vec3>() / k.len() as f32 };
    let cheeks = sorted(s.f.iter().filter(|f| { let q = mid_of(f); q.z < mid.z - 0.2 * a && q.z > mid.z - a && (q.x - mid.x).abs() < 0.8 * a && q.y < mid.y + 0.3 * a }).map(|f| color(f, pic)).collect());
    if cheeks.get(cheeks.len() / 2).is_some_and(|c| (*c - tone).abs().dot(vec3(0.45, 1.0, 1.0)) < 10.0) {
        return vec![];
    }
    let hair: Vec<bool> = s.f.iter().zip(&hard).map(|(f, hard)| {
        let q = mid_of(f);
        let d = (color(f, pic) - tone).abs();
        !hard && q.z > mid.z - 7.0 * a && (q - c).length() < 7.0 * a && 0.45 * d.x + d.y + d.z < 24.0
    }).collect();
    // free: outside of the skull with its cover of hair, or below it behind the face, or it looks at the skull
    let mut free: Vec<bool> = s.f.iter().map(|f| {
        let q = mid_of(f);
        let [x, y, z] = f.v.map(|v| s.p[v as usize]);
        let looks = (y - x).cross(z - x).normalize_or_zero().dot((q - c).normalize_or_zero());
        out(q) > 1.42 || q.z < c.z - 1.05 * r.z || looks < -0.1 && q.y > c.y
    }).collect();
    // the cover is one piece; what else lies close to the skull belongs to what hangs there
    let (ids, list): (Vec<usize>, Vec<Tri>) = (0..s.f.len()).filter(|i| hair[*i] && !free[*i]).map(|i| (i, s.f[i])).unzip();
    let group = islands(&list, s.p.len());
    let count = sizes(&group);
    let most = count.values().copied().max().unwrap_or(0);
    ids.iter().zip(&group).filter(|(_, g)| count[*g] * 8 < most).for_each(|(i, _)| free[*i] = true);
    let mut cover = vec![false; s.p.len()];
    (0..s.f.len()).filter(|i| hair[*i] && !free[*i]).for_each(|i| s.f[i].v.iter().for_each(|v| cover[*v as usize] = true));
    let list: Vec<Tri> = (0..s.f.len()).filter(|i| hair[*i] && free[*i]).map(|i| s.f[i]).collect();
    let mut pieces: HashMap<u32, Vec<u32>> = HashMap::new();
    list.iter().zip(islands(&list, s.p.len())).for_each(|(f, g)| pieces.entry(g).or_default().extend(f.v));
    let of = |v: &u32| s.p[*v as usize];
    let mut pieces: Vec<Vec<u32>> = pieces.into_values().filter(|p| p.len() >= 24 * 3).map(|mut p| { p.sort_unstable(); p.dedup(); p }).filter(|p| Aabb::from_points(p.iter().map(of).collect::<Vec<_>>().iter()).size().max_element() >= 1.1 * a).collect();
    // what goes on over arms or legs is clothes in the colour of the hair
    let limb: Vec<bool> = s.groups.iter().map(|g| ["Arm", "Hand", "Leg", "Foot"].iter().any(|w| g.contains(w))).collect();
    let on_limb = |v: &u32| s.w[*v as usize].iter().max_by(|a, b| a.weight.total_cmp(&b.weight)).is_some_and(|w| limb.get(w.group as usize) == Some(&true));
    // and what goes all around the head is the brim of a hat
    let around = |p: &[u32]| p.iter().fold(0u32, |bits, v| { let d = of(v) - c; bits | 1 << (((d.y.atan2(d.x) / std::f32::consts::TAU + 0.5) * 16.0) as u32).min(15) }).count_ones();
    if pieces.iter().any(|p| around(p) > 13) {
        return vec![];
    }
    // hair from ear to ear lies on neck and shoulders: as one tail it would swing like a board
    pieces.retain(|p| around(p) <= 7 && p.iter().filter(|v| on_limb(v)).count() * 10 <= p.len());
    pieces.sort_unstable();
    let fit = |ids: &Vec<u32>| -> Option<(Vec<Vec3>, Tail)> {
        let mut start: Vec<u32> = ids.iter().copied().filter(|v| cover[*v as usize]).collect();
        if start.len() < 4 {
            // a piece of its own grows where it is near the skull and high; one below the head is a fold of the clothes
            let root = |v: &u32| out(of(v)) - 0.8 * (of(v).z - c.z) / r.z;
            start = ids.iter().copied().min_by(|x, y| root(x).total_cmp(&root(y)).then(x.cmp(y))).into_iter().filter(|v| of(v).z > c.z - 0.5 * r.z && out(of(v)) < 2.4).collect();
        }
        if start.is_empty() {
            return None;
        }
        let root = start.iter().map(of).sum::<Vec3>() / start.len() as f32;
        // a line through the middle: first by how far places are from the root, then by where they are along the line
        let mut far: Vec<f32> = ids.iter().map(|v| of(v).distance(root)).collect();
        far.sort_unstable_by(f32::total_cmp);
        let long = far[(far.len() - 1) * 98 / 100].max(1e-6);
        let mut verts: Vec<(u32, f32)> = ids.iter().map(|v| (*v, (of(v).distance(root) / long).min(1.0))).collect();
        let mut thick: Vec<f32> = vec![];
        let mut line: Vec<Vec3> = vec![];
        for _ in 0..5 {
            const STEPS: usize = 12;
            let mut sum = [(Vec3::ZERO, 0.0f32); STEPS + 1];
            for (v, t) in &verts {
                let x = &mut sum[(t * STEPS as f32).round() as usize];
                *x = (x.0 + of(v), x.1 + 1.0);
            }
            line = sum.iter().filter(|x| x.1 > 0.0).map(|x| x.0 / x.1).collect();
            for _ in 0..3 {
                let old = line.clone();
                for i in 1..line.len() - 1 {
                    line[i] = old[i] * 0.5 + (old[i - 1] + old[i + 1]) * 0.25;
                }
            }
            line[0] = root;
            if line.len() < 3 {
                break;
            }
            (verts, thick) = ids.iter().map(|v| { let (t, far) = along(&line, of(v)); ((*v, t), far) }).unzip();
        }
        if line.len() < 3 || line.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>() < a {
            return None;
        }
        thick.sort_unstable_by(f32::total_cmp);
        let points = (0..=bones).map(|i| at(&line, i as f32 / bones as f32)).collect();
        Some((line, Tail { points, radius: thick[thick.len() / 2], verts }))
    };
    let long = |t: &Tail| t.points.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
    let mut found: Vec<(Vec<Vec3>, Tail)> = pieces.iter().filter_map(fit).collect();
    // the shells and strands of one tail swing as one: their lines run beside each other, closer than they are thick
    'again: loop {
        found.sort_by(|a, b| long(&b.1).total_cmp(&long(&a.1)));
        for i in 0..found.len() {
            for j in i + 1..found.len() {
                let (x, y) = (&found[i], &found[j]);
                let apart = (1..=4).map(|k| along(&x.0, at(&y.0, k as f32 * 0.25)).1).sum::<f32>() / 4.0;
                if apart < 1.5 * (x.1.radius + y.1.radius) {
                    let mut ids: Vec<u32> = x.1.verts.iter().chain(&y.1.verts).map(|v| v.0).collect();
                    ids.sort_unstable();
                    ids.dedup();
                    if let Some(one) = fit(&ids) {
                        found.remove(j);
                        found[i] = one;
                        continue 'again;
                    }
                }
            }
        }
        break;
    }
    // the longest first; as thick as a trunk is clothes, and a short lock above the eyes lies on the forehead
    let mut found: Vec<(Vec<Vec3>, Tail)> = found.into_iter().filter(|f| f.1.radius < 1.1 * a && (long(&f.1) > 2.0 * a || at(&f.0, 1.0).z < mid.z - 0.3 * a)).take(6).collect();
    // dark seams between the strands and the end where a picture was cut: small spots of another colour that hang on
    // nothing but this tail go with it
    found.retain_mut(|(line, t)| {
        let own: HashSet<u32> = t.verts.iter().map(|v| v.0).collect();
        let mut up: Vec<u32> = (0..s.p.len() as u32).collect();
        fn top(up: &mut [u32], mut v: u32) -> u32 {
            while up[v as usize] != v {
                up[v as usize] = up[up[v as usize] as usize];
                v = up[v as usize];
            }
            v
        }
        let mut beside: Vec<u32> = vec![];
        for f in &s.f {
            let rest: Vec<u32> = f.v.iter().copied().filter(|v| !own.contains(v)).collect();
            rest.windows(2).for_each(|w| { let (a, b) = (top(&mut up, w[0]), top(&mut up, w[1])); up[a.max(b) as usize] = a.min(b) });
            if rest.len() < 3 {
                beside.extend(rest.first());
            }
        }
        let beside: HashSet<u32> = beside.into_iter().map(|v| top(&mut up, v)).collect();
        let mut spots: HashMap<u32, Vec<u32>> = HashMap::new();
        for v in 0..s.p.len() as u32 {
            let k = top(&mut up, v);
            if beside.contains(&k) && !own.contains(&v) {
                spots.entry(k).or_default().push(v);
            }
        }
        let mut more: Vec<u32> = spots.into_values().filter(|p| p.len() <= (own.len() / 10).max(8) && p.iter().all(|v| along(line, s.p[*v as usize]).1 < 5.0 * t.radius)).flatten().collect();
        more.sort_unstable();
        t.verts.extend(more.into_iter().map(|v| (v, along(line, s.p[v as usize]).0)));
        // hair that has grown together with the clothes or goes on in another colour would tear there
        let own: HashMap<u32, f32> = t.verts.iter().copied().collect();
        let tied: HashSet<u32> = s.f.iter().filter(|f| f.v.iter().any(|v| !own.contains_key(v))).flat_map(|f| f.v).filter(|v| own.get(v).is_some_and(|k| *k > 0.5)).collect();
        tied.len() * 8 < own.values().filter(|k| **k > 0.5).count()
    });
    found.into_iter().map(|f| f.1).collect()
}
