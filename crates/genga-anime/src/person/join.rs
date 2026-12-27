use super::{Seam, Soup, View, find, find::{below, is_tone, tone}, soup::Tri, view::{lab, texel}};
use image::RgbaImage;
use genga_core::*;
use genga_geo::{bvh::MeshBvh, repair};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// A finer head on a body: both in the world and ready to be put together.
pub struct Joined {
    pub body: Soup,
    pub head: Soup,
    /// how the head was brought to the body: size, then place
    pub scale: f32,
    pub place: Vec3,
    /// 0..1: how alike the head of the body and the new one look at that place
    pub alike: f32,
    /// height where the head begins: the chin
    pub chin: f32,
    /// typical colour (Lab) of the skin of the face, when a human face was found
    pub skin: Option<Vec3>,
    /// slot and picture of the skin that was added below the neck of the head, or that belongs on the band of `seam`
    pub under: Option<(u32, RgbaImage)>,
    /// on a bare chest both are open at the neck, and [`Seam::sew`] makes one skin of them
    pub seam: Option<Seam>,
    /// areas as parts of the square of the size of the head: what stays of the old head beside the new one (a helmet that
    /// is there twice), and what is gone below the chin in front without another in its place (a beard, plaits)
    pub twice: f32,
    pub lost: f32,
}

/// Where a head fits best on a body: by colours and outline from the front, then by depth.
fn fit(h: &View, b: &View, chin: f32) -> Option<(f32, Vec3, f32)> {
    let (h_top, b_top) = (h.at.y, b.at.y);
    let step = (h.w / 60).max(1);
    let from: Vec<(Vec2, Vec3)> = (0..h.h).step_by(step).flat_map(|y| (0..h.w).step_by(step).map(move |x| (x, y))).filter(|(x, y)| h.y[y * h.w + x].is_finite()).map(|(x, y)| (h.place(x as f32, y as f32), h.lab[y * h.w + x])).filter(|(p, _)| p.y > chin).collect();
    let step = (b.w / 90).max(1);
    let to: Vec<Vec2> = (0..b.h).step_by(step).flat_map(|y| (0..b.w).step_by(step).map(move |x| (x, y))).filter(|(x, y)| b.y[y * b.w + x].is_finite()).map(|(x, y)| b.place(x as f32, y as f32)).collect();
    if from.is_empty() || to.is_empty() {
        return None;
    }
    let cost = |s: f32, d: Vec2| {
        let mut sum = 0.0;
        for (p, c) in &from {
            sum += match b.index(*p * s + d).filter(|i| b.y[*i].is_finite()) {
                Some(i) => (b.lab[i] - *c).abs().dot(vec3(0.5, 1.0, 1.0)).min(45.0),
                None => 45.0,
            };
        }
        let (mut out, mut all) = (0.0, 1.0);
        let low = chin * s + d.y;
        for p in to.iter().filter(|p| p.y > low) {
            all += 1.0;
            out += h.index((*p - d) / s).is_none_or(|i| h.y[i].is_infinite()) as u8 as f32;
        }
        sum / from.len() as f32 + 45.0 * out / all
    };
    let tall = h_top - chin;
    let whole = b.at.y - b.place(0.0, b.h as f32).y;
    let mid = |v: &View| v.at.x + 0.5 * v.w as f32 * v.px;
    let mut tries = vec![];
    for i in 0..26 {
        // the head takes a quarter to nearly all of what is seen of the body
        let s = whole / tall * 0.22 * (0.98f32 / 0.22).powf(i as f32 / 25.0);
        for j in -3..=3 {
            for k in -2..=2 {
                tries.push((s, vec2(mid(b) - mid(h) * s + j as f32 * 0.05 * tall * s, b_top - h_top * s + k as f32 * 0.04 * tall * s)));
            }
        }
    }
    let (mut best, mut s, mut d) = tries.into_par_iter().map(|(s, d)| (cost(s, d), s, d)).min_by(|a, b| a.0.total_cmp(&b.0))?;
    let mut by = 0.05;
    while by > 0.002 {
        let mut better = false;
        for (ds, dx, dz) in [(by, 0.0, 0.0), (-by, 0.0, 0.0), (0.0, by, 0.0), (0.0, -by, 0.0), (0.0, 0.0, by), (0.0, 0.0, -by)] {
            let t = s * (1.0 + ds);
            // the middle of the head stays when the size changes
            let c = vec2(mid(h), chin + 0.4 * tall);
            let e = d + c * (s - t) + vec2(dx, dz) * tall * s;
            let q = cost(t, e);
            if q < best {
                (best, s, d, better) = (q, t, e, true);
            }
        }
        if !better {
            by *= 0.6;
        }
    }
    let mut deep: Vec<f32> = (0..h.w * h.h).step_by(7).filter(|i| h.y[*i].is_finite()).filter_map(|i| {
        let p = h.place((i % h.w) as f32, (i / h.w) as f32);
        let j = b.index(p * s + d).filter(|j| b.y[*j].is_finite() && p.y > chin && (b.lab[*j] - h.lab[i]).length() < 18.0)?;
        Some(b.y[j] - h.y[i] * s)
    }).collect();
    if deep.is_empty() {
        return None;
    }
    let half = deep.len() / 2;
    let y = *deep.select_nth_unstable_by(half, f32::total_cmp).1;
    Some((s, vec3(d.x, y, d.y), 1.0 - best / 90.0))
}

pub(super) type Rim = Vec<(u32, [Vec2; 2], u32)>;
/// Edges with a face on one side only, as closed rings; every step knows the UVs and the slot of its face.
pub(super) fn rims(f: &[Tri]) -> Vec<Rim> {
    let mut all: HashMap<[u32; 2], ([Vec2; 2], u32)> = HashMap::new();
    for t in f {
        (0..3).for_each(|k| { all.insert([t.v[k], t.v[(k + 1) % 3]], ([t.uv[k], t.uv[(k + 1) % 3]], t.mat)); });
    }
    let mut next: HashMap<u32, Vec<(u32, [Vec2; 2], u32)>> = HashMap::new();
    let mut open: Vec<_> = all.iter().filter(|(e, _)| !all.contains_key(&[e[1], e[0]])).collect();
    open.sort_unstable_by_key(|e| *e.0);
    for (e, (uv, m)) in &open {
        next.entry(e[0]).or_default().push((e[1], *uv, *m));
    }
    let mut out = vec![];
    for (e, _) in open {
        let (mut ring, mut at) = (vec![], e[0]);
        while let Some((to, uv, m)) = next.get_mut(&at).and_then(|n| n.pop()) {
            ring.push((at, uv, m));
            at = to;
        }
        if ring.len() > 2 && at == e[0] {
            out.push(ring);
        }
    }
    out
}

/// Which faces hang together, over shared vertices.
pub(super) fn islands(f: &[Tri], n: usize) -> Vec<u32> {
    let mut g = genga_geo::topo::Union::new(n);
    f.iter().for_each(|t| { g.join(t.v[0], t.v[1]); g.join(t.v[1], t.v[2]); });
    f.iter().map(|t| g.find(t.v[0])).collect()
}

/// How far every vertex is from an edge, along the surface; MAX where that is more than `most`.
fn away(near: &[Vec<(u32, f32)>], r: &Rim, most: f32) -> Vec<f32> {
    let mut far = vec![f32::MAX; near.len()];
    let mut open: Vec<u32> = r.iter().map(|v| v.0).collect();
    open.iter().for_each(|v| far[*v as usize] = 0.0);
    while !open.is_empty() {
        let mut next = vec![];
        for v in open {
            for (o, l) in &near[v as usize] {
                let d = far[v as usize] + l;
                if d < most && d < far[*o as usize] - 1e-6 {
                    far[*o as usize] = d;
                    next.push(*o);
                }
            }
        }
        next.sort_unstable();
        next.dedup();
        open = next;
    }
    far
}

pub(super) fn sizes(group: &[u32]) -> HashMap<u32, usize> {
    let mut count = HashMap::new();
    group.iter().for_each(|g| *count.entry(*g).or_default() += 1);
    count
}

pub(super) fn color(f: &Tri, pic: &RgbaImage) -> Vec3 {
    let c = (f.uv[0] + f.uv[1] + f.uv[2]) / 3.0;
    let mut s = lab(texel(pic, c));
    f.uv.iter().for_each(|u| s += lab(texel(pic, u.lerp(c, 0.4))));
    s / 4.0
}

/// Takes the head off a body and puts a finer one there, which was made alone and shows the same person.
/// Both look to -Y. The edge of the clothes turns in to the neck, so that no gap shows when the head moves. Where a
/// creature wears nothing there, both stay open for a [`Seam`].
pub fn neck(body: (&Mesh, Affine3A, &RgbaImage), head: (&Mesh, Affine3A, &RgbaImage), metal: super::Metal) -> Result<Joined> {
    match put(body, head, metal, true)? {
        Some(j) => Ok(j),
        None => put(body, head, metal, false)?.ok_or_else(|| Error::other("the head was not joined")),
    }
}
/// `sewn`: make one skin on a bare chest; `None` when the edges there do not allow it.
fn put(body: (&Mesh, Affine3A, &RgbaImage), head: (&Mesh, Affine3A, &RgbaImage), metal: super::Metal, sewn: bool) -> Result<Option<Joined>> {
    let (mut b, mut h) = (Soup::new(&repair::drop_hidden(body.0).0, body.1), Soup::new(&repair::drop_hidden(head.0).0, head.1));
    let bounds = |s: &Soup| Aabb::from_points(s.p.iter());
    let (bb, hb) = (bounds(&b), bounds(&h));
    let view = View::new(&h, head.2, hb.min.z, 420);
    // the chin: below the mouth by half of what lies between mouth and eyes
    let seen = find(&view);
    // green, blue or red: a creature. Its head may be larger, and it keeps its hands
    let creature = seen.as_ref().ok().map(|f| f.skin).or_else(|| tone(&view)).filter(|t| t.y < 3.0 || t.z < 1.0);
    let skin = seen.as_ref().ok().map(|f| f.skin).filter(|_| creature.is_none());
    let eyes = seen.as_ref().ok().and_then(|f| { let [l, r] = [0, 1].map(|k| { let c = f.eyes[k].center(); view.depth(c).map(|y| vec3(c.x, y, c.y)) }); Some([l?, r?]) });
    let chin = match seen {
        Ok(f) => { let (e, m) = ((f.eyes[0].center().y + f.eyes[1].center().y) * 0.5, f.mouth[f.mouth.len() / 2].y); m - 0.62 * (e - m) }
        Err(_) => below(&view).map_or(hb.min.z + 0.33 * hb.size().z, |y| view.place(0.0, y as f32).y),
    };
    let top = View::new(&b, body.2, bb.max.z - if creature.is_some() { 0.60 } else { 0.34 } * bb.size().z, 420);
    let (scale, place, alike) = fit(&view, &top, chin).ok_or_else(|| Error::invalid("the head does not fit on the body: they show nothing in common from the front. Both have to look to -Y and show the same person"))?;
    h.p.iter_mut().for_each(|p| *p = *p * scale + place);
    let chin = chin * scale + place.z;
    let size = h.p.iter().map(|p| p.z).fold(f32::MIN, f32::max) - chin;
    // small faces at the neck, so that a cut there follows the edge of a shirt
    let mid = (hb.min + hb.max).truncate() * 0.5 * scale + place.truncate();
    let high = if creature.is_some() { 0.06 } else { -0.04 };
    h.refine(|p| (p.z < chin + high * size && p.z > chin - size && vec2(p.x, p.y).distance(mid) < 0.5 * size).then_some(0.05 * size));
    if let Some(eyes) = eyes.filter(|_| creature.is_none()) {
        h.tidy();
        super::hair::tips(&mut h, head.2, eyes.map(|e| e * scale + place), metal, (&b, body.2))?;
    }
    let before = h.open();
    let whole = h.mesh(Affine3A::IDENTITY)?;
    let tree = MeshBvh::new(&whole);
    let paint: Vec<Vec3> = h.f.par_iter().map(|f| color(f, head.2)).collect();

    let face_mid = |s: &Soup, f: &Tri| (s.p[f.v[0] as usize] + s.p[f.v[1] as usize] + s.p[f.v[2] as usize]) / 3.0;
    let differ = |a: Vec3, b: Vec3| (a - b).abs().dot(vec3(0.45, 1.0, 1.0));
    // the neck of the new head: skin close to its axis; hair stays as it is
    let is_skin = |c: Vec3| creature.map_or(c.x > 25.0 && c.y > 3.0 && c.z > 1.0 && vec2(c.y, c.z).length() > 9.0, |t| is_tone(c, t));
    let skin_like: Vec<bool> = paint.iter().map(|c| is_skin(*c)).collect();
    let mids: Vec<Vec3> = h.f.iter().map(|f| face_mid(&h, f)).collect();
    let bright = { let mut v: Vec<f32> = mids.iter().zip(&paint).filter(|(m, _)| m.z > chin && m.z < chin + 0.4 * size && m.y < place.y).map(|(_, c)| c.x).collect(); v.sort_unstable_by(f32::total_cmp); v.get(v.len() * 6 / 10).copied().unwrap_or(60.0) };
    let at_neck: Vec<Vec3> = mids.iter().zip(&skin_like).zip(&paint).filter(|((m, s), c)| **s && c.x > bright * 0.62 && m.z < chin - 0.06 * size && m.z > chin - 0.20 * size).map(|((m, _), _)| *m).collect();
    if at_neck.len() < 6 {
        return Err(Error::invalid("the new head has no neck: use a picture of the head that shows the neck below the chin"));
    }
    // around the middle of its outline, not of its points
    let nb = Aabb::from_points(at_neck.iter());
    let axis = vec2((nb.min.x + nb.max.x) * 0.5, (nb.min.y + nb.max.y) * 0.5);
    let mut wide: Vec<f32> = at_neck.iter().map(|p| vec2(p.x, p.y).distance(axis)).collect();
    wide.sort_unstable_by(f32::total_cmp);
    let radius = wide[wide.len() / 2];
    // what of the body is the old head: close to the new one, and rather its colours than those of the clothes
    let near = 0.055 * size;
    // small faces at the collar, so that the cut follows its edge
    b.refine(|p| (p.z > chin - size && p.z < chin + 0.1 * size && vec2(p.x, p.y).distance(axis) < 2.6 * radius).then_some(0.05 * size));
    let before = [b.open(), before];
    let look: Vec<(Vec3, Vec3, f32, Vec3)> = b.f.par_iter().map(|f| {
        let (c, m) = (color(f, body.2), face_mid(&b, f));
        if m.z < chin - 1.6 * size {
            return (c, m, f32::MAX, Vec3::ZERO);
        }
        let hit = tree.nearest(m, 3.0 * near);
        (c, m, hit.map_or(f32::MAX, |h| if tree.contains(m) { 0.0 } else { h.distance }), hit.map_or(Vec3::splat(200.0), |h| paint[h.face as usize]))
    }).collect();
    let area = |s: &Soup, f: &Tri| { let [a, b, c] = f.v.map(|v| s.p[v as usize]); (b - a).cross(c - a).length() * 0.5 / (size * size) };
    let hung: Vec<(Vec3, f32)> = look.iter().zip(&b.f).filter(|((c, m, ..), _)| m.z < chin - 0.05 * size && m.z > chin - 1.5 * size && m.y < axis.y && !is_skin(*c)).map(|(l, f)| (l.1, area(&b, f))).collect();
    let left = |b: &Soup| -> Result<[f32; 2]> {
        let twice = b.f.par_iter().filter(|f| { let m = face_mid(b, f); m.z > chin + 0.3 * size && m.truncate().distance(axis) < size && !tree.contains(m) }).map(|f| area(b, f)).sum::<f32>().max(0.0);
        let rest = MeshBvh::new(&b.mesh(Affine3A::IDENTITY)?);
        let lost = hung.par_iter().filter(|(m, _)| [&rest, &tree].iter().all(|t| t.nearest(*m, 0.08 * size).is_none())).map(|x| x.1).sum::<f32>().max(0.0);
        Ok([twice, lost])
    };
    // the jaw of the old head may be painted like the clothes. It hangs over a neck, which a collar never does
    let solid = MeshBvh::new(&b.mesh(Affine3A::IDENTITY)?);
    let column = |dir: Vec2, z: f32| solid.ray(axis.extend(z), dir.extend(0.0), size).filter(|h| h.normal.truncate().dot(dir) > 0.0).map(|h| h.distance);
    // a creature with a bare chest: that looks like its face, so the head ends at the chin. Shoulder plates in the colour of
    // the helmet belong to the body as well: they hang together with it and keep away from the new head
    let chest: Vec<bool> = (0..96).filter_map(|i| {
        let (d, z) = (Vec2::from_angle(i as f32 / 24.0 * std::f32::consts::TAU), chin - (0.1 + 0.07 * (i / 24) as f32) * size);
        solid.ray(axis.extend(z), d.extend(0.0), size).filter(|h| h.normal.truncate().dot(d) > 0.0).map(|h| is_skin(look[h.face as usize].0))
    }).collect();
    // a helmet that is marked goes with the old head, also the brim that hangs far behind it
    let hats: Vec<u32> = (0..b.groups.len()).filter(|i| b.groups[*i].starts_with("stiff.helmet")).map(|i| i as u32).collect();
    let hat: Vec<bool> = b.w.iter().map(|w| w.iter().any(|w| w.weight > 0.5 && hats.contains(&w.group))).collect();
    let is_hat = |f: &Tri| f.v.iter().all(|v| hat[*v as usize]);
    let floor = if creature.is_some() && chest.iter().filter(|s| **s).count() * 2 > chest.len() { chin - 0.05 * size } else { f32::MIN };
    let mut trunk = vec![false; b.f.len()];
    if floor > f32::MIN {
        let mut at: Vec<Vec<u32>> = vec![vec![]; b.p.len()];
        b.f.iter().enumerate().for_each(|(i, f)| f.v.iter().for_each(|v| at[*v as usize].push(i as u32)));
        let mut open: Vec<usize> = (0..b.f.len()).filter(|i| look[*i].1.z < floor).collect();
        open.iter().for_each(|i| trunk[*i] = true);
        while let Some(i) = open.pop() {
            for o in b.f[i].v.iter().flat_map(|v| &at[*v as usize]).map(|o| *o as usize) {
                let (c, m, d, _) = look[o];
                // its bare back goes on up to the new head
                let back = (m.truncate() - axis).normalize_or_zero().y > 0.3 && d > 0.0;
                if !trunk[o] && !is_hat(&b.f[o]) && (back || !is_skin(c) && d > 0.5 * near) && m.z < chin + 0.4 * size {
                    trunk[o] = true;
                    open.push(o);
                }
            }
        }
    }
    let jaw = |m: Vec3| {
        let (d, r) = ((m.truncate() - axis).normalize_or_zero(), m.truncate().distance(axis));
        m.z > chin - 0.6 * size && m.z < chin + 0.1 * size && column(d, m.z).is_some_and(|c| (c - r).abs() < 0.02 * size)
            && (1..7).filter_map(|k| column(d, m.z - 0.05 * size * k as f32)).any(|c| c < (r - 0.05 * size).min(1.35 * radius))
    };
    let cloth: Vec<Vec3> = look.iter().filter(|l| l.1.z > chin - 1.3 * size && l.1.z < chin - 0.45 * size && l.2 > 1.5 * near).map(|l| l.0).collect();
    let every = (cloth.len() / 400).max(1);
    // all colours of the new head: the tip of a longer pony tail lies away from it
    let every_head = (paint.len() / 250).max(1);
    let (alike_head, mut first): (Vec<f32>, Vec<f32>) = look.par_iter().zip(&b.f).zip(&trunk).map(|(((c, m, d, own), f), trunk)| {
        if *trunk || m.z < chin - 1.5 * size {
            return (-1.0, -1.0);
        }
        if is_hat(f) || jaw(*m) {
            return (1.0, 1.0);
        }
        let mut other: Vec<f32> = cloth.iter().step_by(every).map(|k| differ(*c, *k)).collect();
        other.sort_unstable_by(f32::total_cmp);
        let other = other.get(other.len() / 20).copied().unwrap_or(40.0);
        let same = differ(*c, *own).min(paint.iter().step_by(every_head).map(|k| differ(*c, *k)).fold(60.0, f32::min) + 5.0);
        let color = ((other - same) / 14.0).tanh();
        let far = (d / near).min(if color > 0.8 { 1.0 } else { 3.0 });
        // clothes that look outward stay, however close the bare neck of the new head comes to them
        let [x, y, z] = f.v.map(|v| b.p[v as usize]);
        let lining = (y - x).cross(z - x).normalize_or_zero().truncate().dot((m.truncate() - axis).normalize_or_zero()) < -0.2;
        if color < -0.4 && m.z < chin && !lining {
            return (color, color);
        }
        // the lining of a collar that grew together with the old neck
        let soft = if *d < 0.35 * near { color.max(-0.4) } else { color };
        // well above the chin and close to the new head there is nothing else
        let high = smoothstep(chin + 0.05 * size, chin + 0.30 * size, m.z);
        (color, soft * (1.0 - 0.6 * high) + 1.1 * (1.0 - far) + 0.7 * high)
    }).unzip();
    // the old neck goes, however far from the new one, and with it stains in the colour of the clothes: around them
    // most is skin
    let bare: Vec<(usize, Vec2, f32, f32)> = look.par_iter().enumerate().filter_map(|(i, (_, m, ..))| {
        let (d, r) = (m.truncate() - axis, m.truncate().distance(axis));
        (r < 1.35 * radius && m.z > floor.max(chin - 0.6 * size) && m.z < chin + 0.05 * size && column(d.normalize_or_zero(), m.z)? > r - 0.02 * size).then(|| {
            let [x, y, z] = b.f[i].v.map(|v| b.p[v as usize]);
            (i, d.normalize_or_zero(), m.z, (y - x).cross(z - x).length())
        })
    }).collect();
    let old: Vec<usize> = bare.par_iter().filter(|a| alike_head[a.0] > 0.0 || bare.iter().filter(|o| (o.2 - a.2).abs() < 0.08 * size && o.1.dot(a.1) > 0.5).map(|o| o.3 * alike_head[o.0].signum()).sum::<f32>() > 0.0).map(|a| a.0).collect();
    old.into_iter().for_each(|i| first[i] = first[i].max(0.8));
    // a little into the clothes, where the picture has no skin any more
    let value = b.even(&first).into_iter().zip(&hat).map(|(v, hat)| if *hat { 0.6 } else { v + 0.12 }).collect();
    b.split_off(value);
    if b.f.is_empty() {
        return Err(Error::invalid("nothing of the body would be left; is \"body\" a whole figure and \"part\" its head?"));
    }

    if sewn && floor > f32::MIN {
        // what is left of the old neck in front, with the dark shade of the old chin, along an even line
        let value = b.p.iter().map(|p| {
            let d = p.truncate() - axis;
            let wide = 1.2 * (1.0 - smoothstep(0.1, 0.4, d.normalize_or_zero().y));
            (wide - d.length() / radius).min((p.z - chin) / (0.1 * size) + 1.5).clamp(-1.0, 1.0)
        }).collect();
        b.split_off(value);
    }
    b.threads(&before[0], axis, size);
    b.stumps(&before[0], axis, size);
    b.ledges(&before[0], axis, size)?;
    b.teeth(&before[0], axis, size);
    let mut edge = b.new_rims(&before[0]);
    // a bare chest: the skin of body and head becomes one, along an even line that keeps above the edge of the body
    let bare_chest = sewn && floor > f32::MIN;
    let open = if bare_chest { opening(&mut b, &mut edge, axis, size, chin) } else { None };
    if bare_chest && open.is_none() {
        return Ok(None);
    }
    let low = edge.iter().flatten().map(|r| b.p[r.0 as usize]).filter(|p| vec2(p.x, p.y).distance(axis) < 3.0 * radius && p.z > chin - 0.8 * size).map(|p| p.z).fold(chin, f32::min);
    let bottom = low - 0.16 * size;
    // what the top of the head looks like
    let crown = { let mut v: Vec<Vec3> = mids.iter().zip(&paint).filter(|(m, _)| m.z > chin + 0.75 * size).map(|(_, c)| *c).collect(); v.sort_unstable_by(|a, b| a.x.total_cmp(&b.x)); v.get(v.len() / 2).copied().unwrap_or_default() };
    let hair_vert = {
        let mut n = vec![(0.0f32, 0.0f32); h.p.len()];
        for (f, (c, s)) in h.f.iter().zip(paint.iter().zip(&skin_like)) {
            let hair = !(*s && c.x > bright * 0.62) && c.x < bright * 0.8 && differ(*c, crown) < 26.0;
            f.v.iter().for_each(|v| { n[*v as usize].0 += hair as u8 as f32; n[*v as usize].1 += 1.0 });
        }
        n.into_iter().map(|(a, b)| a / f32::max(b, 1.0)).collect::<Vec<_>>()
    };
    // the picture of the head may show the edge of a shirt: only skin goes on into the clothes of the body
    let shirt: Vec<Vec3> = {
        let list: Vec<Tri> = h.f.iter().zip(mids.iter().zip(&paint)).filter(|(f, (m, c))| m.z < chin - 0.05 * size && differ(**c, crown) > 26.0 && {
            let c = (f.uv[0] + f.uv[1] + f.uv[2]) / 3.0;
            f.uv.iter().any(|u| !is_skin(lab(texel(head.2, c.lerp(*u, 0.85)))))
        }).map(|x| *x.0).collect();
        let group = islands(&list, h.p.len());
        let mut area: HashMap<u32, f32> = HashMap::new();
        list.iter().zip(&group).for_each(|(f, g)| { let [a, b, c] = f.v.map(|v| h.p[v as usize]); *area.entry(*g).or_default() += (b - a).cross(c - a).length() * 0.5 });
        list.iter().zip(&group).filter(|(_, g)| area[*g] > 0.02 * size * size).flat_map(|(f, _)| { let p = f.v.map(|v| h.p[v as usize]); [p[0], p[1], p[2], (p[0] + p[1] + p[2]) / 3.0] }).collect()
    };
    let keep: Vec<f32> = h.p.iter().zip(&hair_vert).map(|(p, hair)| {
        if let Some((_, line)) = &open {
            let d = p.truncate() - axis;
            let z = if d.length() < 1.6 * radius { line_at(line, d.to_angle()) } else { chin - 0.05 * size };
            return if *hair > 0.5 { -1.0 } else { ((z - p.z) / (0.1 * size)).clamp(-1.0, 1.0) };
        }
        if p.z > chin - 0.03 * size || *hair > 0.5 {
            return -1.0;
        }
        let out = vec2(p.x, p.y).distance(axis) / radius - 1.45;
        let edge = 0.035 * size;
        let shirt = shirt.iter().map(|s| s.distance_squared(*p)).fold(4.0 * edge * edge, f32::min).sqrt();
        out.max((bottom - p.z) / (0.1 * size)).max((edge - shirt) / edge).clamp(-1.0, 1.0)
    }).collect();
    h.split_off(keep);
    // the neck goes on down and is closed there, in the colours that it has all around its edge; they run together
    let around_neck = |r: &Rim| {
        let d: Vec<Vec2> = r.iter().map(|r| { let p = h.p[r.0 as usize]; vec2(p.x, p.y) - axis }).collect();
        let turned: f32 = (0..d.len()).map(|i| d[i].angle_to(d[(i + 1) % d.len()])).sum();
        open.is_some() || r.len() >= 6 && turned.abs() > 3.0 && r.iter().map(|r| h.p[r.0 as usize].z).sum::<f32>() / r.len() as f32 <= chin
    };
    // the tip of a pony tail that was cut is no neck
    let (rings, holes): (Vec<Rim>, Vec<Rim>) = h.new_rims(&before[1]).into_iter().partition(around_neck);
    let shut = |s: &mut Soup, list: &[Rim]| list.iter().for_each(|r| s.close(r, &r.iter().map(|r| r.0).collect::<Vec<_>>()));
    shut(&mut h, &holes);
    let slot = h.f.iter().map(|f| f.mat + 1).max().unwrap_or(0).max(head.0.materials.len() as u32);
    let near_edge: Vec<(Vec3, Vec3)> = h.f.iter().filter(|f| is_skin(color(f, head.2))).map(|f| {
        let c = (f.uv[0] + f.uv[1] + f.uv[2]) / 3.0;
        (face_mid(&h, f), f.uv.iter().map(|u| Vec3::from(texel(head.2, c.lerp(*u, 0.5)).map(f32::from))).sum::<Vec3>() / 3.0)
    }).filter(|x| x.0.z < chin + 0.1 * size).collect();
    if let Some((ring, _)) = open {
        let mut rings = rings;
        let Some(k) = around(&h, &rings, axis) else { return Ok(None) };
        let own = rings.swap_remove(k);
        shut(&mut h, &rings);
        shut(&mut b, &edge);
        let Some(mut seam) = Seam::new((&b, &ring), (&h, &own), axis) else { return Ok(None) };
        // the colours of the skin at both edges; where a strap or armour is there, those of the skin nearest to it
        let (near_body, hard): (Vec<(bool, Vec3, Vec3)>, Vec<_>) = b.f.iter().filter(|f| face_mid(&b, f).z > chin - 0.5 * size).map(|f| {
            let c = (f.uv[0] + f.uv[1] + f.uv[2]) / 3.0;
            (is_skin(color(f, body.2)), face_mid(&b, f), f.uv.iter().map(|u| Vec3::from(texel(body.2, c.lerp(*u, 0.5)).map(f32::from))).sum::<Vec3>() / 3.0)
        }).partition(|x| x.0);
        let [near_body, hard] = [near_body, hard].map(|l| l.into_iter().map(|x| (x.1, x.2)).collect::<Vec<_>>());
        // a strap is narrow, armour goes on
        let count = |l: &[(Vec3, Vec3)], p: Vec3| l.iter().filter(|x| x.0.distance_squared(p) < (0.09 * size).powi(2)).count() as f32;
        seam.armour(|p| { let (a, b) = (count(&hard, p), count(&near_body, p)); a / (a + b).max(1.0) }, 0.10 * size);
        let tint = |list: &[(Vec3, Vec3)], p: Vec3| {
            let (sum, all) = list.iter().fold((Vec3::ZERO, 1e-20f32), |(s, a), (q, c)| { let d = q.distance_squared(p) / (size * size); let w = (-d / 0.0016).exp() + 1e-3 * (-d / 0.02).exp(); (s + *c * w, a + w) });
            sum / all
        };
        let pic = seam.picture([&|a| tint(&near_body, seam.place(a, 0.0)), &|a| tint(&near_edge, seam.place(a, 1.0)), &|a| tint(&hard, seam.place(a, 0.0))]);
        // what lies inside can go, but nothing at the edges
        let mut all = b.clone();
        all.append(&h, 0);
        if !seam.sew(&mut all, 0, 2) {
            return Ok(None);
        }
        let mut hidden = repair::unseen(&all.mesh(Affine3A::IDENTITY)?).into_iter();
        for (s, ring) in [(&mut b, &ring), (&mut h, &own)] {
            let ends: HashSet<u32> = ring.iter().map(|r| r.0).collect();
            s.f.retain(|f| !hidden.next().unwrap_or(false) || f.v.iter().any(|v| ends.contains(v)));
        }
        b.forget();
        let [twice, lost] = left(&b)?;
        return Ok(Some(Joined { body: b, head: h, scale, place, alike, chin, skin, under: Some((slot, pic)), seam: Some(seam), twice, lost }));
    }
    let own = h.p.len();
    let (wide, tall, rows) = (128u32, 48u32, 5);
    let mut under = RgbaImage::new(wide, tall * rings.len().max(1) as u32);
    for (k, ring) in rings.iter().enumerate() {
        let n = ring.len();
        let around: Vec<Vec3> = ring.iter().map(|r| {
            let p = h.p[r.0 as usize];
            let (sum, all) = near_edge.iter().fold((Vec3::ZERO, 1e-20f32), |(s, a), (q, c)| { let w = (-q.distance_squared(p) / (0.05 * size).powi(2)).exp(); (s + *c * w, a + w) });
            sum / all
        }).collect();
        let one = around.iter().sum::<Vec3>() / n as f32;
        for (x, y) in (0..tall).flat_map(|y| (0..wide).map(move |x| (x, y))) {
            let at = |v: u32, n: u32| ((v as f32 - 1.5) / (n as f32 - 4.0)).clamp(0.0, 1.0);
            let f = at(x, wide) * n as f32;
            let c = around[f as usize % n].lerp(around[(f as usize + 1) % n], f.fract()).lerp(one, smoothstep(0.05, 0.9, at(y, tall))).to_array().map(|v| v.round() as u8);
            under.put_pixel(x, k as u32 * tall + y, image::Rgba([c[0], c[1], c[2], 255]));
        }
        let uv = |i: usize, t: f32| vec2((2.0 + i as f32 / n as f32 * (wide as f32 - 4.0)) / wide as f32, 1.0 - (k as f32 + (2.0 + t * (tall as f32 - 4.0)) / tall as f32) / rings.len() as f32);
        let mut last: Vec<u32> = ring.iter().map(|r| r.0).collect();
        for r in 1..=rows {
            let (t0, t) = ((r - 1) as f32 / rows as f32, r as f32 / rows as f32);
            let row: Vec<u32> = ring.iter().map(|x| {
                let (p, w) = (h.p[x.0 as usize], h.w[x.0 as usize].clone());
                h.vert(p.with_z(lerp(p.z, (p.z - 0.10 * size).min(bottom), t)), w)
            }).collect();
            for i in 0..n {
                let j = (i + 1) % n;
                h.f.push(Tri { v: [last[j], last[i], row[i]], uv: [uv(i + 1, t0), uv(i, t0), uv(i, t)], mat: slot });
                h.f.push(Tri { v: [last[j], row[i], row[j]], uv: [uv(i + 1, t0), uv(i, t), uv(i + 1, t)], mat: slot });
            }
            last = row;
        }
        let w = h.w[last[0] as usize].clone();
        let end = h.vert(vec3(axis.x, axis.y, bottom - 0.06 * size), w);
        for i in 0..n {
            h.f.push(Tri { v: [last[(i + 1) % n], last[i], end], uv: [uv(i + 1, 1.0), uv(i, 1.0), uv(i, 1.0)], mat: slot });
        }
    }
    let under = (!rings.is_empty()).then_some((slot, under));

    let typical: Vec<Vec3> = cloth.iter().step_by(every).copied().collect();
    let cloth = MeshBvh::new(&b.mesh(Affine3A::IDENTITY)?);
    for ring in edge {
        let high = ring.iter().map(|r| b.p[r.0 as usize].z).sum::<f32>() / ring.len() as f32;
        if high > chin - 1.2 * size {
            // hair that touched the edge has left its colour there: the lining takes that of the clothes beside it
            let odd: Vec<bool> = ring.par_iter().map(|(_, uv, _)| {
                let c = lab(texel(body.2, uv[0].lerp(uv[1], 0.5)));
                let mut d: Vec<f32> = typical.iter().map(|k| differ(c, *k)).collect();
                d.sort_unstable_by(f32::total_cmp);
                d.get(d.len() / 10).is_some_and(|d| *d > 12.0)
            }).collect();
            let n = ring.len();
            let ring: Rim = ring.iter().enumerate().map(|(i, r)| match (0..n / 2).flat_map(|k| [(i + k) % n, (i + n - k) % n]).find(|j| !odd[*j]) {
                Some(j) if j != i && ring[j].2 == r.2 => (r.0, [ring[j].1[0]; 2], r.2),
                _ => *r,
            }).collect();
            b.turn_in(&ring, axis.extend(0.0), Vec3::Z, radius, size);
        }
    }
    // below the edge of the clothes the neck stays inside of them, and just above it draws in towards that
    // scraps of the old neck inside of the new one do not count
    let least = 0.85 * radius;
    let most = |p: Vec3| {
        let d = vec2(p.x, p.y) - axis;
        let dir = d.normalize_or_zero();
        // a creature may be thinner than its neck is wide
        let thin = (0..4).filter(|_| floor > f32::MIN).filter_map(|k| {
            let mut from = 0.0;
            for _ in 0..4 {
                let hit = cloth.ray((axis + dir * from).extend(p.z - 0.02 * size * k as f32), dir.extend(0.0), least - from)?;
                from += hit.distance + 1e-4 * size;
                if hit.normal.truncate().dot(dir) > 0.0 {
                    return Some((from - 0.03 * size).max(0.0));
                }
            }
            None
        }).fold(f32::MAX, f32::min);
        (0..4).filter_map(|k| {
            let under = 0.02 * size * k as f32;
            cloth.ray((axis + dir * least).extend(p.z - under), dir.extend(0.0), (d.length() - least + 0.03 * size).max(0.0)).map(|hit| least + hit.distance - 0.015 * size + 0.8 * under)
        }).fold(f32::MAX, f32::min).max(least).min(thin)
    };
    let behind = |p: Vec3| floor > f32::MIN && { let d = p.truncate() - axis; d.length() < 1.2 * radius && d.y > 0.3 * d.length() };
    // how much a place goes in: the neck does, the jaw above it and hair do not, whatever the colour of its ends. On a bare
    // chest the edge is close under the chin
    let goes = |i: usize, p: Vec3| {
        if hair_vert.get(i).is_some_and(|h| *h > 0.5) {
            return 0.0;
        }
        let from = if behind(p) { 0.16 } else if floor > f32::MIN { 0.03 } else { -0.06 };
        let far = if i < own { p.truncate().distance(axis) / radius } else { 0.0 };
        smoothstep(0.0, 0.08, from - (p.z - chin) / size) * (1.0 - smoothstep(1.35, 1.6, far))
    };
    let draw = |p: &mut Vec3, by: f32| *p = (axis + (vec2(p.x, p.y) - axis) * by).extend(p.z);
    // the same all around: a neck that gives way to every notch of an edge has pleats like torn paper
    let most = {
        const N: usize = 64;
        let inner = |(i, p): (usize, &Vec3)| (goes(i, *p) > 0.0).then_some(p.z);
        let (lo, hi) = h.p.iter().enumerate().filter_map(inner).fold((f32::MAX, f32::MIN), |(a, b), z| (a.min(z), b.max(z)));
        let (rows, reach) = ((((hi - lo) / (0.02 * size)).max(0.0) as usize + 2).min(200), 1.6 * radius);
        let at = |i: usize, j: usize| (axis + Vec2::from_angle(i as f32 / N as f32 * std::f32::consts::TAU) * reach).extend(lerp(lo, hi, j as f32 / (rows - 1) as f32));
        let mut field: Vec<f32> = (0..N * rows).into_par_iter().map(|k| most(at(k % N, k / N)).min(reach)).collect();
        // the narrowest place near by, then even
        for even in [false, true] {
            field = (0..N * rows).map(|k| {
                let (i, j) = (k % N, k / N);
                let near = (j.saturating_sub(1)..(j + 2).min(rows)).flat_map(|j| (N - 3..=N + 3).map(move |d| (j, d))).map(|(j, d)| field[j * N + (i + d) % N]);
                if even { let (sum, n) = near.fold((0.0, 0.0), |(s, n), v| (s + v, n + 1.0)); sum / n } else { near.fold(f32::MAX, f32::min) }
            }).collect();
        }
        move |p: Vec3| {
            let turn = ((p.truncate() - axis).to_angle() / std::f32::consts::TAU).rem_euclid(1.0) * N as f32;
            let up = ((p.z - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0) * (rows - 1) as f32;
            let (i, j) = (turn as usize % N, (up as usize).min(rows - 2));
            let row = |j: usize| lerp(field[j * N + i], field[j * N + (i + 1) % N], turn.fract());
            lerp(row(j), row(j + 1), up - j as f32)
        }
    };
    let much: Vec<f32> = h.p.iter().enumerate().map(|(i, p)| goes(i, *p)).collect();
    for (p, much) in h.p.iter_mut().zip(&much).filter(|x| *x.1 > 0.0) {
        let r = vec2(p.x, p.y).distance(axis);
        draw(p, lerp(1.0, (most(*p) / r.max(1e-6)).min(1.0), *much));
    }
    // the middle of a large face may still come out
    for _ in 0..3 {
        let mut by = vec![1.0f32; h.p.len()];
        for f in &h.f {
            let m = f.v.iter().map(|v| h.p[*v as usize]).sum::<Vec3>() / 3.0;
            let k = most(m) / vec2(m.x, m.y).distance(axis).max(1e-6);
            f.v.iter().for_each(|v| by[*v as usize] = by[*v as usize].min(k));
        }
        h.p.iter_mut().zip(&much).zip(by).for_each(|((p, much), by)| draw(p, lerp(1.0, by, *much)));
    }
    // now that both are closed at the neck, what lies inside of each can go
    let bare = |s: &Soup| -> Result<Soup> { Ok(Soup::new(&repair::drop_hidden(&s.mesh(Affine3A::IDENTITY)?).0, Affine3A::IDENTITY)) };
    let (mut b, h) = (bare(&b)?, bare(&h)?);
    b.forget();
    let [twice, lost] = left(&b)?;
    Ok(Some(Joined { body: b, head: h, scale, place, alike, chin, skin, under, seam: None, twice, lost }))
}
/// The edge that goes once around the axis, the longest one.
fn around(s: &Soup, edge: &[Rim], axis: Vec2) -> Option<usize> {
    let long = |r: &Rim| (0..r.len()).map(|i| s.p[r[i].0 as usize].distance(s.p[r[(i + 1) % r.len()].0 as usize])).sum::<f32>();
    (0..edge.len()).filter(|k| super::sew::order(&edge[*k].iter().map(|r| s.p[r.0 as usize]).collect::<Vec<_>>(), axis).is_some()).max_by(|a, b| long(&edge[*a]).total_cmp(&long(&edge[*b])))
}
/// Takes the opening of a bare chest out of the edges and makes it even. Gives it, and by angle the height where the neck
/// of the head is cut for it: above that edge, but never in the chin.
fn opening(b: &mut Soup, edge: &mut Vec<Rim>, axis: Vec2, size: f32, chin: f32) -> Option<(Rim, Vec<f32>)> {
    let ring = edge.swap_remove(around(b, edge, axis)?);
    let mut p: Vec<Vec3> = ring.iter().map(|r| b.p[r.0 as usize]).collect();
    super::sew::calm(&mut p, 24);
    ring.iter().zip(&p).for_each(|(r, p)| b.p[r.0 as usize] = *p);
    let o = super::sew::order(&p, axis)?;
    let n = 96;
    let mut line: Vec<f32> = (0..n).map(|k| {
        let a = k as f32 / n as f32 * std::f32::consts::TAU;
        let near = |x: f32| (x - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        let z = o.iter().filter(|x| near(x.1).abs() < 0.12).map(|x| p[x.0].z).fold(f32::MIN, f32::max);
        // higher behind, where head and back run into each other
        let most = chin + 0.14 * smoothstep(-0.2, 0.6, a.sin()) * size;
        (z + 0.07 * size).max(chin - 0.075 * size).min(most)
    }).collect();
    super::sew::calm(&mut line, 20);
    Some((ring, line))
}
fn line_at(line: &[f32], angle: f32) -> f32 {
    let a = (angle / std::f32::consts::TAU).rem_euclid(1.0) * line.len() as f32;
    lerp(line[a as usize % line.len()], line[(a as usize + 1) % line.len()], a.fract())
}

impl Soup {
    /// Edges with a face on one side only, by the places of their ends: cutting numbers vertices anew.
    pub(super) fn open(&self) -> HashSet<[u32; 3]> {
        rims(&self.f).iter().flatten().map(|r| self.p[r.0 as usize].to_array().map(f32::to_bits)).collect()
    }
    /// The rings that were not open before.
    pub(super) fn new_rims(&self, before: &HashSet<[u32; 3]>) -> Vec<Rim> {
        rims(&self.f).into_iter().filter(|r| r.iter().filter(|v| before.contains(&self.p[v.0 as usize].to_array().map(f32::to_bits))).count() * 2 < r.len()).collect()
    }
    /// Turns a rough opinion per face (above 0 = belongs to it) into an even one per vertex: neighbours agree, and
    /// islands join what is around them.
    pub(super) fn even(&self, first: &[f32]) -> Vec<f32> {
        let b = self;
        let mut sides: HashMap<[u32; 2], [usize; 2]> = HashMap::new();
        for (i, f) in b.f.iter().enumerate() {
            for k in 0..3 {
                let (x, y) = (f.v[k], f.v[(k + 1) % 3]);
                sides.entry([x.min(y), x.max(y)]).and_modify(|e| e[1] = i).or_insert([i, i]);
            }
        }
        let mut beside: Vec<Vec<usize>> = vec![vec![]; b.f.len()];
        let mut pairs: Vec<_> = sides.values().filter(|e| e[0] != e[1]).collect();
        pairs.sort_unstable();
        pairs.into_iter().for_each(|e| { beside[e[0]].push(e[1]); beside[e[1]].push(e[0]) });
        let mut mark = first.to_vec();
        for _ in 0..14 {
            mark = (0..mark.len()).into_par_iter().map(|i| { let n = &beside[i]; if n.is_empty() { mark[i] } else { 0.45 * first[i] + 0.55 * n.iter().map(|j| mark[*j]).sum::<f32>() / n.len() as f32 } }).collect();
        }
        for yes in [false, true] {
            let (ids, list): (Vec<usize>, Vec<Tri>) = (0..b.f.len()).filter(|i| (mark[*i] > 0.0) == yes).map(|i| (i, b.f[i])).unzip();
            let group = islands(&list, b.p.len());
            let count = sizes(&group);
            let most = count.values().copied().max().unwrap_or(0);
            for (i, g) in ids.iter().zip(&group) {
                if count[g] * 8 < most {
                    mark[*i] = if yes { -0.3 } else { 0.3 };
                }
            }
        }
        let mut value = vec![(0.0f32, 0.0f32); b.p.len()];
        for (f, m) in b.f.iter().zip(&mark) {
            f.v.iter().for_each(|v| { let x = &mut value[*v as usize]; x.0 += m.clamp(-0.6, 0.6); x.1 += 1.0 });
        }
        let mut value: Vec<f32> = value.iter().map(|v| if v.1 > 0.0 { v.0 / v.1 } else { -1.0 }).collect();
        for _ in 0..3 {
            let mut sum = vec![(0.0f32, 0.0f32); b.p.len()];
            for f in &b.f {
                for k in 0..3 {
                    let (x, y) = (f.v[k] as usize, f.v[(k + 1) % 3] as usize);
                    (sum[x].0, sum[x].1) = (sum[x].0 + value[y], sum[x].1 + 1.0);
                    (sum[y].0, sum[y].1) = (sum[y].0 + value[x], sum[y].1 + 1.0);
                }
            }
            value = value.iter().zip(sum).map(|(v, s)| if s.1 > 0.0 { 0.5 * v + 0.5 * s.0 / s.1 } else { *v }).collect();
        }
        value
    }
    /// Cuts where the values pass 0 and throws away what lies above, and crumbs.
    pub(super) fn split_off(&mut self, mut value: Vec<f32>) {
        let value = self.cut_values(&mut value);
        self.f.retain(|f| f.v.iter().map(|v| value[*v as usize]).sum::<f32>() < 0.0);
        self.crumbs(24);
    }
    /// After a cut: takes away what hangs on the rest by a thread only, and the thread. Colours of the clothes that are
    /// painted on the old head leave such pieces. `before`: what was open before the cut; `size`: about that of a head.
    pub(super) fn threads(&mut self, before: &HashSet<[u32; 3]>, axis: Vec2, size: f32) {
        let wide = 0.02 * size;
        let rim: Vec<Vec3> = self.new_rims(before).iter().flat_map(|r| (0..r.len()).flat_map(|i| {
            let (a, b) = (self.p[r[i].0 as usize], self.p[r[(i + 1) % r.len()].0 as usize]);
            (0..4).map(move |k| a.lerp(b, k as f32 * 0.25))
        }).collect::<Vec<_>>()).collect();
        let Some(low) = rim.iter().map(|p| p.z).min_by(f32::total_cmp) else { return };
        let near: Vec<bool> = self.p.par_iter().map(|p| p.z > low - wide && rim.iter().any(|r| r.distance_squared(*p) < wide * wide)).collect();
        // the pieces that are left without a strip along the cut
        let inner: Vec<usize> = (0..self.f.len()).filter(|i| self.f[*i].v.iter().all(|v| !near[*v as usize])).collect();
        let group = islands(&inner.iter().map(|i| self.f[*i]).collect::<Vec<_>>(), self.p.len());
        let touches: HashSet<u32> = {
            let of: HashMap<u32, u32> = inner.iter().zip(&group).flat_map(|(i, g)| self.f[*i].v.map(|v| (v, *g))).collect();
            self.f.iter().filter(|f| f.v.iter().any(|v| near[*v as usize])).flat_map(|f| f.v).filter_map(|v| of.get(&v).copied()).collect()
        };
        // area, and the directions around the axis
        let mut about: HashMap<u32, (f32, u32)> = HashMap::new();
        for (i, g) in inner.iter().zip(&group) {
            let [a, b, c] = self.f[*i].v.map(|v| self.p[v as usize]);
            let (x, turn) = (about.entry(*g).or_default(), ((a + b + c) / 3.0).truncate() - axis);
            x.0 += (b - a).cross(c - a).length() * 0.5;
            x.1 |= 1 << (((turn.y.atan2(turn.x) / std::f32::consts::TAU + 0.5) * 16.0) as u32).min(15);
        }
        let most = about.values().map(|x| x.0).fold(0.0, f32::max);
        let goes = |g: &u32| { let x = about[g]; touches.contains(g) && x.0 < most.min(0.08 * size * size) && x.1.count_ones() < 8 };
        if !about.keys().any(goes) {
            return;
        }
        let mut stay: Vec<Option<bool>> = vec![None; self.f.len()];
        inner.iter().zip(&group).for_each(|(i, g)| stay[*i] = Some(!goes(g)));
        let ends = |yes: bool| -> Vec<Vec3> { inner.iter().filter(|i| stay[**i] == Some(yes)).flat_map(|i| self.f[*i].v).map(|v| self.p[v as usize]).filter(|p| p.z > low - 6.0 * wide).collect() };
        let (kept, gone) = (ends(true), ends(false));
        let mut k = 0;
        let keep: Vec<bool> = self.f.par_iter().zip(&stay).map(|(f, s)| s.unwrap_or_else(|| {
            let m = f.v.iter().map(|v| self.p[*v as usize]).sum::<Vec3>() / 3.0;
            let to = |l: &[Vec3]| l.iter().map(|p| p.distance_squared(m)).fold(f32::MAX, f32::min).sqrt();
            let own = to(&kept);
            own < 3.0 * wide && own < to(&gone)
        })).collect();
        self.f.retain(|_| { k += 1; keep[k - 1] });
    }
    /// Whether an edge goes around the axis.
    fn around(&self, r: &Rim, axis: Vec2) -> bool {
        let d: Vec<Vec2> = r.iter().map(|v| self.p[v.0 as usize].truncate() - axis).collect();
        (0..d.len()).map(|i| d[i].perp_dot(d[(i + 1) % d.len()]).atan2(d[i].dot(d[(i + 1) % d.len()]))).sum::<f32>().abs() > 3.0
    }
    /// The neighbours of every vertex and how far they are.
    fn beside(&self) -> Vec<Vec<(u32, f32)>> {
        let mut near: Vec<Vec<(u32, f32)>> = vec![vec![]; self.p.len()];
        for f in &self.f {
            for k in 0..3 {
                let (a, b) = (f.v[k], f.v[(k + 1) % 3]);
                let l = self.p[a as usize].distance(self.p[b as usize]);
                near[a as usize].push((b, l));
                near[b as usize].push((a, l));
            }
        }
        near
    }
    /// After a cut: a pony tail that had grown onto a hood leaves a stump in the colour of the hood. From an open edge
    /// that does not go around the axis the cut moves on along the surface until the opening would get wider.
    pub(super) fn stumps(&mut self, before: &HashSet<[u32; 3]>, axis: Vec2, size: f32) {
        let near = self.beside();
        const STEPS: usize = 20;
        let (step, most) = (0.025 * size, 0.025 * size * STEPS as f32);
        let mut value = vec![-1.0f32; self.p.len()];
        for r in self.new_rims(before).iter().filter(|r| !self.around(r, axis)) {
            let long: f32 = (0..r.len()).map(|i| self.p[r[i].0 as usize].distance(self.p[r[(i + 1) % r.len()].0 as usize])).sum();
            if long < 0.15 * size {
                continue;
            }
            let far = away(&near, r, most);
            let wide = |t: f32| -> f32 {
                self.f.iter().map(|f| {
                    let mut ends = vec![];
                    for k in 0..3 {
                        let (a, b) = (f.v[k] as usize, f.v[(k + 1) % 3] as usize);
                        if (far[a] < t) != (far[b] < t) {
                            ends.push(self.p[a].lerp(self.p[b], if far[a].max(far[b]) == f32::MAX { 0.5 } else { (t - far[a]) / (far[b] - far[a]) }));
                        }
                    }
                    if let [a, b] = ends[..] { a.distance(b) } else { 0.0 }
                }).sum()
            };
            let all: Vec<f32> = std::iter::once(long).chain((1..STEPS).map(|k| wide(k as f32 * step))).collect();
            let least = all.iter().copied().fold(f32::MAX, f32::min);
            let to = all.iter().rposition(|l| *l < 1.1 * least).unwrap_or(0) as f32 * step;
            // an opening that closes by itself was a cap, and that goes as a whole
            if to > 0.0 {
                value.iter_mut().zip(&far).for_each(|(v, d)| *v = v.max(((to - d) / step).max(-1.0)));
            }
        }
        if value.iter().any(|v| *v > 0.0) {
            self.split_off(value);
        }
    }
    /// After a cut: hair that lay on a collar leaves teeth at its edge. Behind the axis nothing narrow stands above the
    /// edge beside it.
    pub(super) fn teeth(&mut self, before: &HashSet<[u32; 3]>, axis: Vec2, size: f32) {
        const N: usize = 72;
        let near = self.beside();
        let mut value = vec![-1.0f32; self.p.len()];
        for r in self.new_rims(before).iter().filter(|r| self.around(r, axis)) {
            let turn = |p: Vec3| ((p.truncate() - axis).to_angle() / std::f32::consts::TAU).rem_euclid(1.0) * N as f32;
            let mut high = [f32::MIN; N];
            for i in 0..r.len() {
                let (a, b) = (self.p[r[i].0 as usize], self.p[r[(i + 1) % r.len()].0 as usize]);
                (0..8).map(|k| a.lerp(b, k as f32 / 8.0)).for_each(|p| { let h = &mut high[turn(p) as usize % N]; *h = h.max(p.z) });
            }
            for i in 0..N {
                if high[i] == f32::MIN {
                    high[i] = (1..N).flat_map(|k| [high[(i + k) % N], high[(i + N - k) % N]]).find(|h| *h > f32::MIN).unwrap_or(0.0);
                }
            }
            let around = |h: &[f32; N], f: &dyn Fn(&mut dyn Iterator<Item = f32>) -> f32| -> [f32; N] { std::array::from_fn(|i| f(&mut (0..11).map(|k| h[(i + N + k - 5) % N]))) };
            let low = around(&high, &|h| h.fold(f32::MAX, f32::min));
            let open = around(&low, &|h| h.fold(f32::MIN, f32::max));
            let even = around(&open, &|h| h.sum::<f32>() / 11.0);
            let far = away(&near, r, 0.25 * size);
            for (v, p) in self.p.iter().enumerate().filter(|(v, _)| far[*v] < f32::MAX) {
                let back = (p.truncate() - axis).normalize_or_zero().y;
                if back > 0.2 {
                    let (t, i) = (turn(*p), turn(*p) as usize % N);
                    let to = lerp(even[i], even[(i + 1) % N], t.fract()).min(open[i]) + (0.5 - back).max(0.0) * 0.5 * size;
                    value[v] = value[v].max(((p.z - to) / (0.05 * size)).clamp(-1.0, 1.0));
                }
            }
        }
        if value.iter().any(|v| *v > 0.2) {
            self.split_off(value);
        }
    }
    /// After a cut: hair that hung over a hood and had grown onto it leaves its end, a thin sheet that stands off. Behind
    /// the axis the edge moves down to where no such sheet is left, with air under it and under that the clothes.
    pub(super) fn ledges(&mut self, before: &HashSet<[u32; 3]>, axis: Vec2, size: f32) -> Result<()> {
        let near = self.beside();
        let mut far = vec![f32::MAX; self.p.len()];
        for r in self.new_rims(before) {
            far.iter_mut().zip(away(&near, &r, 0.25 * size)).for_each(|(f, d)| *f = f.min(d));
        }
        let tree = MeshBvh::new(&self.mesh(Affine3A::IDENTITY)?);
        let off: Vec<f32> = self.f.par_iter().map(|f| {
            let m = f.v.iter().map(|v| self.p[*v as usize]).sum::<Vec3>() / 3.0;
            if f.v.iter().any(|v| far[*v as usize] == f32::MAX) || (m.truncate() - axis).normalize_or_zero().y < 0.2 {
                return -1.0;
            }
            let mut at = m - Vec3::Z * 1e-3 * size;
            for _ in 0..3 {
                let Some(h) = tree.ray(at, -Vec3::Z, 0.3 * size) else { break };
                let gap = m.z - at.z + h.distance;
                // out of the sheet itself, then onto what lies below
                if h.normal.z < 0.0 && gap > 0.035 * size {
                    break;
                }
                if h.normal.z > 0.2 && gap > 0.01 * size {
                    return 1.0;
                }
                at = at - Vec3::Z * (h.distance + 1e-3 * size);
            }
            -1.0
        }).collect();
        // then an even line below all of it
        const N: usize = 72;
        let turn = |p: Vec3| ((p.truncate() - axis).to_angle() / std::f32::consts::TAU).rem_euclid(1.0) * N as f32;
        let (mut low, top) = ([f32::MAX; N], self.p.iter().zip(&far).filter(|x| *x.1 < f32::MAX).map(|x| x.0.z).fold(f32::MIN, f32::max));
        for (f, _) in self.f.iter().zip(&off).filter(|x| *x.1 > 0.0) {
            f.v.iter().map(|v| self.p[*v as usize]).for_each(|p| { let l = &mut low[turn(p) as usize % N]; *l = l.min(p.z - 0.015 * size) });
        }
        if low.iter().filter(|l| **l < f32::MAX).count() < 3 {
            return Ok(());
        }
        let low: [f32; N] = std::array::from_fn(|i| (0..5).map(|k| low[(i + N + k - 2) % N]).fold(top, f32::min));
        let even: [f32; N] = std::array::from_fn(|i| (0..5).map(|k| low[(i + N + k - 2) % N]).sum::<f32>() / 5.0);
        let value = self.p.iter().zip(&far).map(|(p, d)| {
            let t = turn(*p);
            if *d == f32::MAX { -1.0 } else { ((p.z - lerp(even[t as usize % N], even[(t as usize + 1) % N], t.fract())) / (0.03 * size)).clamp(-1.0, 1.0) }
        }).collect();
        self.split_off(value);
        Ok(())
    }
    /// Throws away pieces of few faces.
    pub(super) fn crumbs(&mut self, least: usize) {
        let group = islands(&self.f, self.p.len());
        let count = sizes(&group);
        let mut k = group.iter();
        self.f.retain(|_| count[k.next().unwrap()] > least);
    }
    /// An open edge around a neck or a wrist: even, and turned in down to it, so that no gap shows. `mid`: a place
    /// on the axis; `up`: out of the opening; `radius` of what comes out; `size`: about that of a head.
    pub(super) fn turn_in(&mut self, ring: &Rim, mid: Vec3, up: Vec3, radius: f32, size: f32) {
        let b = self;
        let ids: Vec<u32> = ring.iter().map(|r| r.0).collect();
        let n = ids.len();
        for _ in 0..4 {
            let old: Vec<Vec3> = ids.iter().map(|i| b.p[*i as usize]).collect();
            for i in 0..n {
                b.p[ids[i] as usize] = old[i] * 0.5 + (old[(i + 1) % n] + old[(i + n - 1) % n]) * 0.25;
            }
        }
        let mut last = ids.clone();
        let far = ids.iter().map(|i| (b.p[*i as usize] - mid).reject_from(up).length()).fold(f32::MAX, f32::min) > 3.0 * radius;
        // a small hole or one elsewhere is only closed
        let rows: &[(f32, f32)] = if n < 10 || far { &[] } else { &[(0.06, 0.010), (0.40, 0.055), (1.06, 0.13)] };
        for (to, down) in rows {
            // never outward: where the edge is closer than the neck, that would be a flap in front of it
            let row: Vec<u32> = ids.iter().map(|i| {
                let d = b.p[*i as usize] - mid;
                let high = d.dot(up);
                let flat = d - up * high;
                let w = b.w[*i as usize].clone();
                b.vert(mid + up * (high - down * size) + flat.normalize_or_zero() * lerp(flat.length(), (radius * 0.80).min(flat.length() * 0.85), *to), w)
            }).collect();
            for i in 0..n {
                let j = (i + 1) % n;
                let (_, uv, mat) = ring[i];
                b.f.push(Tri { v: [last[j], last[i], row[i]], uv: [uv[1], uv[0], uv[0]], mat });
                b.f.push(Tri { v: [last[j], row[i], row[j]], uv: [uv[1], uv[0], uv[1]], mat });
            }
            last = row;
        }
        b.close(ring, &last);
    }
    /// A lid in the colours of the edge `ring`, on the vertices `ids` that go with it.
    fn close(&mut self, ring: &Rim, ids: &[u32]) {
        let n = ids.len();
        let mid = ids.iter().map(|i| self.p[*i as usize]).sum::<Vec3>() / n.max(1) as f32;
        let w = ids.first().map(|i| self.w[*i as usize].clone()).unwrap_or_default();
        let c = self.vert(mid, w);
        for (i, (_, uv, mat)) in ring.iter().enumerate() {
            self.f.push(Tri { v: [ids[(i + 1) % n], ids[i], c], uv: [uv[1], uv[0], uv[0]], mat: *mat });
        }
    }
    /// Another one beside this; its slots of materials come after `slots`.
    pub fn append(&mut self, o: &Soup, slots: u32) {
        let names: Vec<u32> = o.groups.iter().map(|g| self.group(g)).collect();
        let base = self.p.len() as u32;
        self.p.extend(&o.p);
        self.w.extend(o.w.iter().map(|w| w.iter().map(|w| VertWeight { group: names[w.group as usize], ..*w }).collect::<Vec<_>>()));
        self.f.extend(o.f.iter().map(|f| Tri { v: f.v.map(|v| v + base), mat: f.mat + slots, ..*f }));
    }
    /// Cuts the faces where a value given at the vertices passes 0; gives the values of all vertices, new ones too.
    fn cut_values(&mut self, val: &mut Vec<f32>) -> Vec<f32> {
        let mut edges: Vec<[u32; 2]> = self.f.iter().flat_map(|t| (0..3).map(|k| { let (a, b) = (t.v[k], t.v[(k + 1) % 3]); [a.min(b), a.max(b)] })).collect();
        edges.sort_unstable();
        edges.dedup();
        // a vertex close to the line moves onto it, so that no slivers come up
        let mut best: HashMap<u32, (f32, Vec3)> = HashMap::new();
        let cross = |val: &[f32], e: [u32; 2]| { let [i, j] = e.map(|v| val[v as usize]); (i * j < 0.0).then(|| i / (i - j)) };
        for e in &edges {
            let Some(t) = cross(val, *e) else { continue };
            let to = self.p[e[0] as usize].lerp(self.p[e[1] as usize], t);
            for (v, t) in [(e[0], t), (e[1], 1.0 - t)] {
                let far = to.distance(self.p[v as usize]);
                if t < 0.25 && best.get(&v).is_none_or(|x| x.0 > far) {
                    best.insert(v, (far, to));
                }
            }
        }
        for (v, (_, to)) in best {
            (self.p[v as usize], val[v as usize]) = (to, 0.0);
        }
        let cuts: HashMap<[u32; 2], (f32, Vec3)> = edges.into_iter().filter_map(|e| cross(val, e).map(|t| (e, (t, self.p[e[0] as usize].lerp(self.p[e[1] as usize], t))))).collect();
        self.split(&cuts);
        val.resize(self.p.len(), 0.0);
        val.clone()
    }
}
