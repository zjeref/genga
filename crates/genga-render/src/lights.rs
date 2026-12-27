//! Lamps and glowing triangles of a scene, and the tree that finds the important ones.

use genga_core::{Aabb, Affine3A, AreaShape, EvalLight, LightKind, Mat3, Quat, Vec3, Vec3A, vec3};
use genga_kernel::{light::*, math as km};
use rayon::prelude::*;

pub(crate) fn kv(v: Vec3) -> km::V3 {
    km::v3(v.x, v.y, v.z)
}
fn gv(v: km::V3) -> Vec3 {
    vec3(v.x, v.y, v.z)
}

/// One lamp in the kernel's form, and the box or square that stands for it in the ray tree.
/// `None` = gives no light.
pub(crate) fn lamp(l: &EvalLight) -> Option<(Light, Option<Affine3A>)> {
    let d = &*l.light;
    let color = Vec3::from(d.effective_color());
    let power = color * d.energy;
    // lamps that take light away do not exist here
    if !(power.max_element() > 0.0) || !power.is_finite() || !l.transform.is_finite() {
        return None;
    }
    let power = power.max(Vec3::ZERO);
    let m = l.transform.matrix3;
    let axis = |v: Vec3A, or: Vec3| Vec3::from(v).normalize_or(or);
    let (ax, ay, az) = (axis(m.x_axis, Vec3::X), axis(m.y_axis, Vec3::Y), axis(m.z_axis, Vec3::Z));
    let (sx, sy, sz) = (m.x_axis.length(), m.y_axis.length(), m.z_axis.length().max(1e-9));
    let at: Vec3 = l.transform.translation.into();
    let mut o = Light {
        position: kv(at), kind: LIGHT_SPHERE, x: kv(ax), radius: d.shadow_soft_size.max(0.0), y: kv(ay), area: 0.0, dir: kv(-az), flags: if d.use_shadow { LIGHT_SHADOW } else { 0 }, radiance: km::V3::ZERO,
        diffuse: d.diffuse_factor.max(0.0), specular: d.specular_factor.max(0.0), spot_cos: 0.0, spot_smooth: 0.0, sun_size: 0.0, instance: !0, prim: !0, pad: [0; 6],
    };
    let mut shape = None;
    match d.kind {
        LightKind::Point | LightKind::Spot => {
            if d.kind == LightKind::Spot {
                o.kind = LIGHT_SPOT;
                o.spot_cos = (d.spot_size.clamp(0.0, 3.1415) * 0.5).cos();
                o.spot_smooth = (1.0 - o.spot_cos) * d.spot_blend.clamp(0.0, 1.0);
                // a stretched spot has an elliptic cone
                (o.x, o.y) = (kv(ax * (sz / sx.max(1e-9))), kv(ay * (sz / sy.max(1e-9))));
            }
            if o.radius > 0.0 {
                o.area = 4.0 * std::f32::consts::PI * o.radius * o.radius;
                o.radiance = kv(power / (std::f32::consts::PI * o.area));
                o.flags |= LIGHT_HITTABLE;
                shape = Some(Affine3A::from_scale_rotation_translation(Vec3::splat(o.radius), Quat::IDENTITY, at));
            } else {
                o.radiance = kv(power / (4.0 * std::f32::consts::PI)); // intensity
            }
        }
        LightKind::Sun => {
            o.kind = LIGHT_SUN;
            o.position = kv(az);
            let half = (d.angle.clamp(0.0, 3.1415) * 0.5) as f64;
            o.sun_size = (2.0 * (half * 0.5).sin().powi(2)) as f32;
            // `energy` is what a surface facing the sun receives
            let k = std::f64::consts::PI * half.sin().powi(2);
            if k > 1e-12 {
                o.radiance = kv(power / k as f32);
                o.flags |= LIGHT_HITTABLE;
            } else {
                (o.radiance, o.sun_size) = (kv(power), 0.0);
            }
        }
        LightKind::Area => {
            let round = matches!(d.shape, AreaShape::Disk | AreaShape::Ellipse);
            let (w, h) = (d.size, if matches!(d.shape, AreaShape::Rectangle | AreaShape::Ellipse) { d.size_y } else { d.size });
            // the total power does not change with the size, not even through the object's scale
            let (hx, hy) = ((w * sx * 0.5).max(1e-5), (h * sy * 0.5).max(1e-5));
            o.kind = if round { LIGHT_DISK } else { LIGHT_RECT };
            o.area = if round { std::f32::consts::PI * hx * hy } else { 4.0 * hx * hy };
            (o.x, o.y) = (kv(ax * hx), kv(ay * hy));
            o.dir = kv(-ax.cross(ay).normalize_or(az) * if ax.cross(ay).dot(az) < 0.0 { -1.0 } else { 1.0 });
            o.radiance = kv(power / (std::f32::consts::PI * o.area));
            o.flags |= LIGHT_HITTABLE;
            shape = Some(Affine3A::from_mat3_translation(Mat3::from_cols(gv(o.x), gv(o.y), -gv(o.dir)), at));
        }
    }
    Some((o, shape))
}

/// The sun of a Sky Texture. The camera, mirrors and glass see it through the sky's own shader.
pub(crate) fn sun_disc(d: crate::shaders::SunDisc) -> Option<Light> {
    let radiance = Vec3::from(d.radiance).max(Vec3::ZERO);
    if !(radiance.max_element() > 0.0) || !radiance.is_finite() {
        return None;
    }
    let half = d.angle.clamp(1e-4, 3.0) * 0.5;
    Some(Light {
        position: kv(Vec3::from(d.direction).normalize_or(Vec3::Z)), kind: LIGHT_SUN, x: km::V3::ZERO, radius: 0.0, y: km::V3::ZERO, area: 0.0, dir: km::V3::ZERO, flags: LIGHT_SHADOW | LIGHT_HITTABLE | LIGHT_IN_SKY,
        radiance: kv(radiance), diffuse: 1.0, specular: 1.0, spot_cos: 0.0, spot_smooth: 0.0, sun_size: 2.0 * (half * 0.5).sin().powi(2), instance: !0, prim: !0, pad: [0; 6],
    })
}

/// A glowing triangle in world space.
pub(crate) fn triangle(p: [Vec3; 3], radiance: Vec3, textured: bool, instance: u32, prim: u32) -> Option<Light> {
    let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
    let c = e1.cross(e2);
    let l = c.length();
    if !(l > 1e-20) || !l.is_finite() {
        return None;
    }
    Some(Light {
        position: kv(p[0]), kind: LIGHT_TRIANGLE, x: kv(e1), radius: 0.0, y: kv(e2), area: l * 0.5, dir: kv(c / l), flags: LIGHT_SHADOW | LIGHT_HITTABLE | LIGHT_TWO_SIDED | if textured { LIGHT_TEXTURED } else { 0 },
        radiance: kv(radiance), diffuse: 1.0, specular: 1.0, spot_cos: 0.0, spot_smooth: 0.0, sun_size: 0.0, instance, prim, pad: [0; 6],
    })
}

/// One light in place of all triangles of a glowing thing, for drawings: these ask only their few strongest
/// lights, and each triangle alone is weak.
pub(crate) fn thing(parts: &[Light]) -> Option<Light> {
    let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    let (mut flux, mut area, mut facing) = (Vec3::ZERO, 0.0, Vec3::ZERO);
    for l in parts {
        let p = gv(l.position);
        for q in [p, p + gv(l.x), p + gv(l.y)] {
            (lo, hi) = (lo.min(q), hi.max(q));
        }
        (flux, area, facing) = (flux + gv(l.radiance) * l.area, area + l.area, facing + gv(l.dir) * l.area);
    }
    if !(area > 0.0) {
        return None;
    }
    let half = (hi - lo) * 0.5;
    // a body shows a quarter of its skin on average, seen from all sides; an open sheet has two sides
    let skin = area * (1.0 + (facing.length() / area).min(1.0));
    let boxed = 2.0 * (half.x * half.y + half.y * half.z + half.x * half.z);
    Some(Light {
        position: kv((lo + hi) * 0.5), kind: LIGHT_THING, x: kv(half), area: skin * 0.25, radiance: kv(flux / area * (skin * 0.25 / boxed.max(1e-20)).min(1.0)),
        ..parts[0]
    })
}

fn bounds(l: &Light, index: u32) -> LightBounds {
    let at = gv(l.position);
    let lum = l.radiance.x + l.radiance.y + l.radiance.z;
    // `first` is the light's number until the tree is done
    let mut b = LightBounds { first: index, count: 1, axis: l.dir, cos_normals: 1.0, cos_spread: 0.0, ..Default::default() };
    let boxed = match l.kind {
        LIGHT_SPHERE | LIGHT_SPOT => {
            b.power = if l.radius > 0.0 { lum * std::f32::consts::PI * l.radius * l.radius } else { lum };
            if l.kind == LIGHT_SPHERE {
                (b.cos_normals, b.cos_spread) = (-1.0, -1.0);
            } else {
                // stretched spots: be generous
                let k = gv(l.x).length().min(gv(l.y).length()).min(1.0);
                b.cos_spread = ((l.spot_cos.clamp(-1.0, 1.0).acos().tan() / k).atan().max(0.0) + 0.01).min(1.57).cos();
            }
            Aabb::new(at - l.radius, at + l.radius)
        }
        LIGHT_TRIANGLE => {
            b.power = lum * l.area;
            // both sides shine: any direction
            (b.cos_normals, b.cos_spread) = (-1.0, -1.0);
            Aabb::from_points(&[at, at + gv(l.x), at + gv(l.y)])
        }
        _ => {
            b.power = lum * l.area;
            let e = if l.kind == LIGHT_DISK { (gv(l.x).powf(2.0) + gv(l.y).powf(2.0)).map(f32::sqrt) } else { gv(l.x).abs() + gv(l.y).abs() };
            Aabb::new(at - e, at + e)
        }
    };
    (b.lo, b.hi) = (kv(boxed.min), kv(boxed.max));
    b
}
fn merge(a: &LightBounds, b: &LightBounds) -> LightBounds {
    if a.power <= 0.0 {
        return *b;
    }
    if b.power <= 0.0 {
        return *a;
    }
    // smallest cone around both cones of normals
    let (big, small) = if a.cos_normals <= b.cos_normals { (a, b) } else { (b, a) };
    let (tb, ts) = (big.cos_normals.clamp(-1.0, 1.0).acos(), small.cos_normals.clamp(-1.0, 1.0).acos());
    let (ab, asm) = (gv(big.axis), gv(small.axis));
    let between = ab.dot(asm).clamp(-1.0, 1.0).acos();
    let (axis, cos_normals) = if between + ts <= tb {
        (ab, big.cos_normals)
    } else {
        let t = (tb + between + ts) * 0.5;
        if t >= std::f32::consts::PI {
            (ab, -1.0)
        } else {
            let turn = ab.cross(asm);
            (if turn.length_squared() > 1e-12 { Quat::from_axis_angle(turn.normalize(), t - tb) * ab } else { ab }, t.cos())
        }
    };
    LightBounds { lo: a.lo.min(b.lo), hi: a.hi.max(b.hi), power: a.power + b.power, axis: kv(axis), cos_normals, cos_spread: a.cos_spread.min(b.cos_spread), next: 0, first: 0, count: a.count + b.count, pad: 0 }
}

/// What [`Lights::pick`] needs besides the lights.
pub(crate) struct Tree {
    pub nodes: Vec<LightNode>,
    pub trails: Vec<u32>,
    pub sums: Vec<f32>,
    pub guide: Vec<u32>,
}
/// Sorts `lights`, so that the ones below each node follow each other. Also returns the new place of
/// each light.
pub(crate) fn tree(lights: &mut [Light]) -> (Tree, Vec<u32>) {
    let mut leaves: Vec<LightBounds> = lights.par_iter().with_min_len(4096).enumerate().map(|(i, l)| bounds(l, i as u32)).collect();
    let n = leaves.len();
    let mut t = Tree { nodes: vec![LightNode::default(); n.max(2) - 1], trails: vec![0; n], sums: vec![0.0], guide: vec![] };
    match n {
        0 => return (t, vec![]),
        1 => t.nodes[0].child[0] = leaves[0],
        _ => {
            build(&mut t.nodes, 0, &mut leaves, 0, 0);
        }
    }
    // parents come before their children
    let mut way = vec![(0u32, 0u32); t.nodes.len()];
    for (i, node) in t.nodes.iter().enumerate() {
        let (trail, depth) = way[i];
        for (k, c) in node.child.iter().enumerate().filter(|(_, c)| c.count > 0) {
            let w = trail | (k as u32) << depth.min(31);
            if c.count == 1 { t.trails[c.first as usize] = w } else { way[c.next as usize] = (w, depth + 1) }
        }
    }
    let old = lights.to_vec();
    let mut place = vec![0; n];
    for (at, l) in leaves.iter().enumerate() {
        lights[at] = old[l.first as usize];
        place[l.first as usize] = at as u32;
    }
    let total: f64 = leaves.iter().map(|l| l.power.max(0.0) as f64).sum();
    let mut sum = 0.0;
    for l in &leaves {
        sum += l.power.max(0.0) as f64 / total.max(1e-300);
        t.sums.push(sum.min(1.0) as f32);
    }
    let mut at = 0;
    for k in 0..n {
        while at + 1 < n && t.sums[at + 1] <= k as f32 / n as f32 {
            at += 1;
        }
        t.guide.push(at as u32);
    }
    (t, place)
}
/// Fills `nodes`, one fewer than there are lights (two or more); the first is number `me` of the whole
/// tree, the lights start at `first`. Returns the bounds of all.
fn build(nodes: &mut [LightNode], me: u32, l: &mut [LightBounds], first: u32, depth: u32) -> LightBounds {
    let many = l.len() > 256;
    // the trail has 32 bits: deep down, only halve
    let cut = if depth > 12 && (l.len() as f32).log2() > (30 - depth) as f32 { l.len() / 2 } else { split(l) };
    let (a, b) = l.split_at_mut(cut);
    let (own, rest) = nodes.split_first_mut().unwrap();
    let (na, nb) = rest.split_at_mut(cut - 1);
    let part = |nodes: &mut [LightNode], next: u32, l: &mut [LightBounds], first: u32| {
        let b = if l.len() == 1 { l[0] } else { build(nodes, next, l, first, depth + 1) };
        LightBounds { next, first, count: l.len() as u32, ..b }
    };
    let (mut go_a, mut go_b) = (|| part(na, me + 1, a, first), || part(nb, me + cut as u32, b, first + cut as u32));
    let (a, b) = if many { rayon::join(go_a, go_b) } else { (go_a(), go_b()) };
    own.child = [a, b];
    merge(&a, &b)
}
/// Reorder and return where to cut: low cost = small boxes, narrow cones, power kept together.
fn split(l: &mut [LightBounds]) -> usize {
    const BINS: usize = 12;
    if l.len() == 2 {
        return 1;
    }
    let mid = |b: &LightBounds| (gv(b.lo) + gv(b.hi)) * 0.5;
    let c = l.iter().fold(Aabb::EMPTY, |mut a, b| { a.add(mid(b)); a });
    let size = c.size();
    let cost = |b: &LightBounds| {
        if b.power <= 0.0 {
            return 0.0;
        }
        let s = gv(b.hi) - gv(b.lo) + 1e-4 * size.max_element();
        let area = s.x * s.y + s.y * s.z + s.z * s.x;
        let (n, e) = (b.cos_normals.clamp(-1.0, 1.0).acos(), b.cos_spread.clamp(-1.0, 1.0).acos());
        let w = (n + e).min(std::f32::consts::PI);
        // solid angle of the cone of normals, plus the soft part around it
        let cone = std::f32::consts::TAU * (1.0 - n.cos()) + std::f32::consts::FRAC_PI_2 * (2.0 * w * n.sin() - (n - 2.0 * w).cos() - 2.0 * n * n.sin() + n.cos());
        b.power * area * cone.max(1e-3)
    };
    let mut best = (f32::MAX, 0, 0);
    let longest = size.max_element();
    for ax in 0..3 {
        if size[ax] <= 1e-9 {
            continue;
        }
        let mut bins = [LightBounds::default(); BINS];
        for b in l.iter() {
            let k = (((mid(b)[ax] - c.min[ax]) / size[ax] * BINS as f32) as usize).min(BINS - 1);
            bins[k] = merge(&bins[k], b);
        }
        let mut right = [0.0; BINS];
        let mut acc = LightBounds::default();
        for k in (1..BINS).rev() {
            acc = merge(&acc, &bins[k]);
            right[k] = cost(&acc);
        }
        let mut acc = LightBounds::default();
        for k in 1..BINS {
            acc = merge(&acc, &bins[k - 1]);
            let v = (cost(&acc) + right[k]) * longest / size[ax];
            if acc.power > 0.0 && right[k] > 0.0 && v < best.0 {
                best = (v, ax, k);
            }
        }
    }
    if best.0 == f32::MAX {
        return l.len() / 2;
    }
    let (_, ax, cut) = best;
    let mut m = 0;
    for j in 0..l.len() {
        if (((mid(&l[j])[ax] - c.min[ax]) / size[ax] * BINS as f32) as usize).min(BINS - 1) < cut {
            l.swap(j, m);
            m += 1;
        }
    }
    m.clamp(1, l.len() - 1)
}

/// Importance table of a latitude-longitude picture (see `kernel::light::World`): the table, its
/// size, and the average colour.
pub(crate) fn sky_table(w: u32, h: u32, px: &[[f32; 4]]) -> (Vec<f32>, u32, u32, Vec3) {
    // cells of at most 1024 x 512
    let k = w.div_ceil(1024).max(h.div_ceil(512)).max(1);
    let (cw, ch) = (w.div_ceil(k), h.div_ceil(k));
    let rows: Vec<(Vec<f32>, f32, Vec3)> = (0..ch)
        .into_par_iter()
        .map(|cy| {
            let sin = ((cy as f32 + 0.5) / ch as f32 * std::f32::consts::PI).sin();
            let mut row = vec![0.0f32; cw as usize];
            let mut color = Vec3::ZERO;
            // bilinear lookups spread a texel over its neighbours: count one ring more
            let (y0, y1) = ((cy * k).saturating_sub(1), ((cy + 1) * k + 1).min(h));
            for (cx, cell) in row.iter_mut().enumerate() {
                let cx = cx as u32;
                let mut sum = 0.0;
                for y in y0..y1 {
                    for x in (cx * k) as i64 - 1..((cx + 1) * k) as i64 + 1 {
                        let p = px[(y * w + x.rem_euclid(w as i64) as u32) as usize];
                        let c = vec3(p[0], p[1], p[2]).max(Vec3::ZERO);
                        let c = if c.is_finite() { c } else { Vec3::ZERO };
                        sum += c.dot(vec3(0.3, 0.5, 0.2));
                        color += c * sin;
                    }
                }
                *cell = sum * sin;
            }
            let total: f32 = row.iter().sum();
            (row, total, color / ((y1 - y0) * (cw * k + 2 * cw)) as f32)
        })
        .collect();
    let total: f64 = rows.iter().map(|r| r.1 as f64).sum();
    let cells = (cw * ch) as f64;
    let mut out = Vec::with_capacity(((ch + 1) + ch * (cw + 1)) as usize);
    let push = |out: &mut Vec<f32>, v: &mut dyn Iterator<Item = f64>, n: u32, sum: f64| {
        // nothing gets zero odds: dark cells may still hold a little light
        let floor = if sum > 0.0 { sum * 1e-4 / n as f64 } else { 1.0 };
        let all = sum + floor * n as f64;
        let mut acc = 0.0;
        out.push(0.0);
        for (i, x) in v.enumerate() {
            acc += x + floor;
            out.push(if i as u32 + 1 == n { 1.0 } else { (acc / all) as f32 });
        }
    };
    let _ = cells;
    push(&mut out, &mut rows.iter().map(|r| r.1 as f64), ch, total);
    for r in &rows {
        push(&mut out, &mut r.0.iter().map(|x| *x as f64), cw, r.1 as f64);
    }
    let sines: f32 = (0..ch).map(|y| ((y as f32 + 0.5) / ch as f32 * std::f32::consts::PI).sin()).sum();
    let avg = rows.iter().fold(Vec3::ZERO, |a, r| a + r.2) / sines;
    (out, cw, ch, avg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use genga_core::{Rng, look_rotation};
    fn some_lights(n: usize) -> Vec<Light> {
        let mut r = Rng::new(4);
        (0..n)
            .filter_map(|i| {
                let at = r.unit_vec3() * r.range(1.0, 30.0);
                let kind = [LightKind::Point, LightKind::Spot, LightKind::Area][i % 3];
                let light = genga_core::Light { kind, energy: r.range(1.0, 100.0), shape: [AreaShape::Square, AreaShape::Disk][i % 2], size: r.range(0.1, 2.0), ..Default::default() };
                lamp(&EvalLight { object: "l".into(), light: std::sync::Arc::new(light), transform: Affine3A::from_rotation_translation(look_rotation(r.unit_vec3()), at) }).map(|l| l.0)
            })
            .collect()
    }
    fn view(l: &[Light], t: &Tree) -> Lights {
        Lights { list: l.as_ptr(), nodes: t.nodes.as_ptr(), trails: t.trails.as_ptr(), sums: t.sums.as_ptr(), guide: t.guide.as_ptr(), of_triangle: std::ptr::null(), local_count: l.len() as u32, sun_count: 0, first_instance: 0, alone: 0, of_instance: std::ptr::null(), drawn: std::ptr::null(), drawn_count: 0, pad: 0 }
    }
    #[test]
    fn tree_probabilities_add_up_and_match() {
        for n in [1, 2, 3, 7, 300] {
            let mut l = some_lights(n);
            let (t, _) = tree(&mut l);
            let v = view(&l, &t);
            let mut r = Rng::new(9);
            for len in [0.0, 3.0] {
                let at = Receiver { p: kv(r.unit_vec3() * 5.0), n: kv(r.unit_vec3()), one_sided: true, len };
                let sum: f32 = (0..l.len()).map(|i| unsafe { v.pick_pdf(&at, i as u32) }).sum();
                // a branch can turn out to hold nothing useful: then this look at the lights is lost
                assert!(sum < 1.001 && (n > 1 || sum > 0.999 || sum == 0.0), "{n}: {sum}");
                for _ in 0..200 {
                    let (i, p) = unsafe { v.pick(&at, r.f32()) };
                    let q = if p > 0.0 { unsafe { v.pick_pdf(&at, i) } } else { 0.0 };
                    assert!((p - q).abs() <= 1e-3 * p, "{n}: {p} {q}");
                }
            }
        }
    }
    /// The tree never says "nothing" where a light does reach, and prefers strong ones.
    #[test]
    fn tree_finds_what_matters() {
        let mut l = some_lights(300);
        let (t, _) = tree(&mut l);
        let v = view(&l, &t);
        let mut r = Rng::new(2);
        let (mut err, mut flat) = (0.0f64, 0.0f64);
        for _ in 0..200 {
            let at = Receiver { p: kv(r.unit_vec3() * r.range(0.0, 20.0)), n: kv(r.unit_vec3()), one_sided: true, len: 0.0 };
            let e = |i: u32| {
                let t = l[i as usize].sample(at.p, km::v2(0.4, 0.6));
                let c = t.dir.dot(at.n).max(0.0) * (t.radiance.x + t.radiance.y + t.radiance.z);
                if !(t.pdf > 0.0) { 0.0 } else if t.pdf.is_finite() { c / t.pdf } else { c }
            };
            let total: f64 = (0..l.len() as u32).map(|i| e(i) as f64).sum();
            for i in 0..l.len() as u32 {
                let p = unsafe { v.pick_pdf(&at, i) } as f64;
                let c = e(i) as f64;
                assert!(p > 0.0 || c < 1e-6 * total, "light {i} would be missed: {c} of {total}");
                if c > 0.0 && total > 0.0 {
                    err += c * c / p / (total * total);
                    flat += c * c * l.len() as f64 / (total * total);
                }
            }
        }
        assert!(err * 3.0 < flat, "tree {err:.1}, uniform {flat:.1}");
    }
    /// Thousands of triangles far away are picked by power, near ones by looking closer: both must agree
    /// with the odds that other code asks for.
    #[test]
    fn many_triangles_are_picked_as_often_as_they_say() {
        let mut r = Rng::new(6);
        let mut l: Vec<Light> = (0..3000).filter_map(|i| {
            let at = r.unit_vec3();
            let mut side = || r.unit_vec3() * 0.05;
            triangle([at, at + side(), at + side()], Vec3::splat(1.0 + (i % 3) as f32), false, 0, i)
        }).collect();
        let old = l.clone();
        let (t, place) = tree(&mut l);
        assert!(old.iter().zip(&place).all(|(o, p)| l[*p as usize].prim == o.prim));
        let v = view(&l, &t);
        for far in [0.0, 1.05, 3.0, 20.0] {
            let at = Receiver { p: km::v3(far, 0.0, 0.0), n: km::v3(-1.0, 0.0, 0.0), one_sided: true, len: if far == 0.0 { 2.0 } else { 0.0 } };
            let sum: f32 = (0..l.len()).map(|i| unsafe { v.pick_pdf(&at, i as u32) }).sum();
            assert!((sum - 1.0).abs() < 2e-3, "{far}: {sum}");
            for k in 0..4000 {
                let (i, p) = unsafe { v.pick(&at, (k as f32 + 0.5) / 4000.0) };
                let q = unsafe { v.pick_pdf(&at, i) };
                assert!(p > 0.0 && (p - q).abs() <= 1e-3 * p, "{far}: {p} {q}");
            }
        }
    }
    #[test]
    fn sky_average_and_odds() {
        let (w, h) = (64, 32);
        let px: Vec<[f32; 4]> = (0..w * h).map(|i| if i / w < h / 2 { [2.0, 1.0, 0.5, 0.0] } else { [0.0; 4] }).collect();
        let (t, cw, ch, avg) = sky_table(w, h, &px);
        assert_eq!((cw, ch), (64, 32));
        assert!((avg - vec3(1.0, 0.5, 0.25)).abs().max_element() < 0.06, "{avg}");
        assert!(t[(ch / 2) as usize] > 0.9 && t[ch as usize] == 1.0);
        let world = genga_kernel::types::World { start: 0, volume: !0, map: px.as_ptr().cast(), map_width: w, map_height: h, cdf: t.as_ptr(), cdf_width: cw, cdf_height: ch, constant: kv(avg), mist_start: 0.0, mist_color: km::V3::ZERO, mist_depth: 0.0, medium: Default::default() };
        // the estimate of the irradiance from above is right
        let n = 4096;
        let (mut e, mut other) = (0.0, 0);
        for i in 0..n {
            let s = unsafe { world.sample(genga_kernel::sampling::Sampler::new(0, 0, i, 12, 1).pair(0)) };
            let p = unsafe { world.pdf(s.dir) };
            // on the line between two cells rounding may choose the neighbour
            other += ((p / s.pdf - 1.0).abs() > 0.01 && s.dir.z.abs() < 0.99) as u32;
            e += s.radiance.x * s.dir.z.max(0.0) / s.pdf / n as f32;
        }
        assert!(other < 40, "{other}");
        assert!((e - 2.0 * std::f32::consts::PI).abs() < 0.1, "{e}");
    }
}
