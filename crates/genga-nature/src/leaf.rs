//! Twigs with leaves, drawn leaf by leaf from their outline: from the lower ones to the upper ones, each with its fold,
//! its veins and a little shade on what lies under it.

use crate::{kind::{Leaf, Sit}, paint::{Picture, hex}};
use genga_core::*;
use std::f32::consts::PI;

/// Half the width of a leaf at t (0 stalk, 1 tip), for a leaf of length 1.
fn outline(l: &Leaf, t: f32) -> f32 {
    if !(0.0..=1.0).contains(&t) { return -1.0 }
    let half = l.width / 2.0;
    match l.shape.as_str() {
        // widest above the middle, with round lobes and sharp bays
        "lobed" => {
            let body = (PI * t.powf(1.25)).sin().max(0.0).powf(0.62) * (0.72 + 0.36 * t);
            let lobe = (PI * (t * l.lobes as f32 + 0.12)).sin().abs().powf(0.7);
            half * body * (0.56 + 0.44 * lobe)
        }
        // five points: a wide foot, two lobes to the sides, a long one ahead
        "ivy" => {
            let foot = smoothstep(0.0, 0.05, t) * 0.72;
            let side = (1.0 - ((t - 0.34) / 0.17).abs()).max(0.0) * 0.55;
            let body = foot * smoothstep(1.02, 0.25, t) + side * 0.6;
            half * body.min(1.0)
        }
        // long and narrow, widest near its foot
        "lance" => half * (PI * t.powf(0.62)).sin().max(0.0).powf(0.8),
        _ => half * (PI * t.powf(0.85)).sin().max(0.0).powf(0.8),
    }
}
struct Placed {
    foot: Vec2,
    angle: f32,
    len: f32,
    /// turned away around its own length, and lifted
    roll: f32,
    tone: f32,
    warm: f32,
    seed: u32,
}
/// One picture: a twig that comes in from below, in the middle.
pub fn twig(l: &Leaf, size: usize, seed: u64, bare: bool, snow: bool) -> Picture {
    // drawn at twice the size
    let n = size * 2;
    let mut p = Picture::new(n, n);
    let mut r = Rng::new(seed ^ 0x51DE);
    let mut lines: Vec<(Vec2, Vec2, f32)> = vec![];
    let mut leaves: Vec<Placed> = vec![];
    let mut needles: Vec<Needle> = vec![];
    let along = |from: Vec2, angle: f32, len: f32, bend: f32, steps: usize| -> Vec<(Vec2, f32)> {
        let mut at = from;
        (0..=steps).map(|i| { let a = angle + bend * i as f32 / steps as f32; let out = (at, a); at += Vec2::from_angle(a) * len / steps as f32; out }).collect()
    };
    // the long ones reach from edge to edge
    let whole = matches!(l.sit, Sit::Frond | Sit::Strand | Sit::Spray);
    let main = if whole { along(vec2(0.5, 0.0), PI / 2.0 + r.range(-0.03, 0.03), 0.93, r.range(-0.06, 0.06), 12) } else { along(vec2(0.5 + r.range(-0.02, 0.02), 0.0), PI / 2.0 + r.range(-0.1, 0.1), 0.66, r.range(-0.3, 0.3), 12) };
    if l.sit != Sit::Strand { for w in main.windows(2) { lines.push((w[0].0, w[1].0, 0.0085 * (1.0 - w[0].0.y * 0.8))) } }
    let leaf = |r: &mut Rng, foot: Vec2, angle: f32, size: f32| Placed { foot, angle, len: l.length * size * r.range(0.82, 1.15), roll: r.range(-0.75, 0.75), tone: r.range(-1.0, 1.0), warm: r.f32(), seed: r.next_u32() };
    // a tuft at the end of every twig: that is how leaves of an oak sit
    let tuft = |r: &mut Rng, leaves: &mut Vec<Placed>, at: Vec2, angle: f32, count: u32| {
        for i in 0..count {
            let a = angle + (i as f32 / (count - 1).max(1) as f32 - 0.5) * 3.6 + r.range(-0.2, 0.2);
            let place = leaf(r, at, a, 1.0 - 0.18 * ((a - angle).abs() / 1.8));
            leaves.push(place);
        }
    };
    // a point anywhere on the main stem
    let on = |t: f32| { let x = t.clamp(0.0, 0.999) * 12.0; let i = x as usize; (main[i].0.lerp(main[i + 1].0, x - i as f32), main[i].1) };
    match l.sit {
        Sit::Needles => {
            // brushes: every side twig ends in a fan of long needles
            for i in 0..=l.branches {
                let t = lerp(0.12, 1.0, i as f32 / l.branches as f32);
                let (at, a) = on(t);
                let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                let path = if i == l.branches { along(at, a, 0.13, 0.1, 6) } else { along(at, a + side * r.range(0.6, 0.95), lerp(0.36, 0.2, t) * r.range(0.85, 1.1), -side * r.range(0.2, 0.6), 6) };
                for w in path.windows(2) { lines.push((w[0].0, w[1].0, 0.0055)) }
                for (j, (q, b)) in path.iter().enumerate().skip(1) {
                    let count = if j == 6 { 26 } else { 13 };
                    for n in 0..count {
                        let fan = (n as f32 / (count - 1) as f32 - 0.5) * if j == 6 { 2.5 } else { 2.0 };
                        needles.push(Needle { foot: *q, angle: b + fan + r.range(-0.1, 0.1), len: l.length * r.range(0.72, 1.1) * (1.0 - 0.1 * fan.abs()), wide: l.length * l.width * 0.5, tone: r.f32() });
                    }
                }
            }
        }
        Sit::Spray => {
            // a flat branch: side twigs that get shorter to the tip, all of them full of short needles
            let mut paths = vec![(main.iter().map(|m| m.0).collect::<Vec<Vec2>>(), 0.93)];
            for i in 0..l.branches * 2 {
                let t = lerp(0.07, 0.97, (i as f32 + 0.5) / (l.branches * 2) as f32);
                let (at, a) = on(t);
                let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                let len = 0.46 * ((1.0 - t) * 1.25).min(1.0).powf(0.8) * smoothstep(-0.12, 0.16, t) * r.range(0.8, 1.08) + 0.03;
                let path = along(at, a + side * r.range(0.72, 0.95), len, -side * r.range(0.15, 0.4), 8);
                for w in path.windows(2) { lines.push((w[0].0, w[1].0, 0.0038)) }
                paths.push((path.iter().map(|p| p.0).collect(), len));
            }
            for (path, len) in paths {
                let n = (len / 0.0085) as usize;
                for j in 0..n {
                    let x = (j as f32 + 0.5) / n as f32 * (path.len() - 1) as f32;
                    let (a, b) = (path[x as usize], path[(x as usize + 1).min(path.len() - 1)]);
                    let way = (b - a).to_angle();
                    for s in [-1.0, 1.0] { needles.push(Needle { foot: a.lerp(b, x.fract()), angle: way + s * r.range(0.5, 0.95), len: l.length * r.range(0.75, 1.15), wide: l.length * l.width * 0.5, tone: r.f32() }) }
                }
            }
        }
        Sit::Frond => {
            for i in 0..l.branches * 2 {
                let t = lerp(0.1, 0.995, (i as f32 + 0.5) / (l.branches * 2) as f32);
                let (at, a) = on(t);
                let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                // long in the middle, short at both ends, and they lean forward more and more
                let len = (PI * (0.14 + 0.8 * t)).sin().max(0.12).powf(0.7);
                let turn = a + side * lerp(1.12, 0.32, t.powf(1.4)) + r.range(-0.07, 0.07);
                let mut p = leaf(&mut r, at, turn, len);
                p.roll *= 0.5;
                leaves.push(p);
            }
        }
        Sit::Strand => {
            for i in 0..l.branches {
                let x = (i as f32 + 0.5) / l.branches as f32;
                let path = along(vec2(lerp(0.12, 0.88, x) + r.range(-0.03, 0.03), 0.0), PI / 2.0 + r.range(-0.08, 0.08), r.range(0.74, 0.95), r.range(-0.12, 0.12), 24);
                for w in path.windows(2) { lines.push((w[0].0, w[1].0, 0.003)) }
                for (j, (q, b)) in path.iter().enumerate().skip(1) {
                    let s = if j % 2 == 0 { 1.0 } else { -1.0 };
                    for (s, turn) in [(s, 0.45), (-s, 0.3)] { let turn = b + s * r.range(turn - 0.15, turn + 0.25); let p = leaf(&mut r, *q, turn, 1.0 - 0.3 * j as f32 / 24.0); leaves.push(p) }
                }
            }
        }
        Sit::Tufts | Sit::Pairs => {}
    }
    for i in 0..if matches!(l.sit, Sit::Tufts | Sit::Pairs) { l.branches } else { 0 } {
        let t = lerp(0.2, 0.92, (i as f32 + 0.3) / l.branches as f32);
        let (at, a) = main[(t * 12.0) as usize];
        let side = if i % 2 == 0 { 1.0 } else { -1.0 };
        if l.sit == Sit::Pairs {
            // the outline of the whole twig is round: longest below the middle
            let len = 0.43 * (PI * (0.16 + 0.8 * t)).sin().max(0.35) * r.range(0.88, 1.1);
            let path = along(at, a + side * r.range(0.8, 1.15), len, -side * r.range(0.1, 0.55), 12);
            for w in path.windows(2) { lines.push((w[0].0, w[1].0, 0.0036)) }
            for j in 0..l.tuft {
                let (q, b) = path[(12.0 * (0.16 + 0.8 * j as f32 / l.tuft as f32)) as usize];
                let s = if (j + i) % 2 == 0 { 1.0 } else { -1.0 };
                let turn = b + s * r.range(0.55, 1.15);
                let place = leaf(&mut r, q, turn, 1.0 - 0.15 * j as f32 / l.tuft as f32);
                leaves.push(place);
            }
            let (q, b) = path[12];
            for s in [-0.5, 0.0, 0.5] { let turn = b + s + r.range(-0.15, 0.15); let place = leaf(&mut r, q, turn, 0.9); leaves.push(place) }
            continue;
        }
        let len = lerp(0.34, 0.2, t) * r.range(0.85, 1.12);
        let path = along(at, a + side * r.range(0.75, 1.1), len, -side * r.range(0.1, 0.5), 6);
        for w in path.windows(2) { lines.push((w[0].0, w[1].0, 0.0042)) }
        for j in [2, 4] {
            let (q, b) = path[j];
            let s = if (j / 2 + i as usize).is_multiple_of(2) { 1.0 } else { -1.0 };
            let turn = b + s * r.range(0.7, 1.2);
            let place = leaf(&mut r, q, turn, 0.85);
            leaves.push(place);
        }
        let (q, b) = path[6];
        tuft(&mut r, &mut leaves, q, b, l.tuft);
    }
    let (q, b) = main[12];
    if !matches!(l.sit, Sit::Tufts | Sit::Pairs) {
    } else if l.sit == Sit::Pairs {
        for j in 0..5 { let (q, b) = main[4 + j * 2 - j / 4]; let s = if j % 2 == 0 { 0.8 } else { -0.8 }; let place = leaf(&mut r, q, b + s, 1.0); leaves.push(place) }
        for s in [-0.7, 0.0, 0.6] { let place = leaf(&mut r, q, b + s, 1.0); leaves.push(place) }
    } else {
        tuft(&mut r, &mut leaves, q, b, l.tuft + 1);
    }
    // the lower ones first, in an order that mixes neighbours
    for i in (1..leaves.len()).rev() { leaves.swap(i, r.index(i + 1)) }

    // without leaves the twigs are all there is: more of them, and thick enough to be seen
    if bare {
        leaves.clear();
        let old = lines.clone();
        for (a, b, w) in old.iter().filter(|l| l.2 < 0.006) {
            let way = (*b - *a).to_angle();
            for s in [-1.0f32, 1.0] { if r.f32() < 0.5 { continue } let path = along(*b, way + s * r.range(0.5, 0.9), r.range(0.05, 0.12), -s * 0.4, 3); for q in path.windows(2) { lines.push((q[0].0, q[1].0, w * 0.75)) } }
        }
        lines.iter_mut().for_each(|l| l.2 *= 1.25);
    }
    let wood = hex(&l.twig);
    for (a, b, w) in &lines { stroke(&mut p, *a, *b, *w, wood) }
    // the dark ones lie below
    needles.sort_by(|a, b| a.tone.total_cmp(&b.tone));
    for n in needles.iter().filter(|_| !bare) {
        let c = hex(&l.bottom).lerp(hex(&l.top), n.tone) * lerp(0.8, 1.12, n.tone);
        let end = n.foot + Vec2::from_angle(n.angle) * n.len;
        stroke(&mut p, n.foot, end, n.wide, c.lerp(hex(&l.vein), smoothstep(0.8, 1.0, n.tone) * 0.5));
    }
    let (top, bottom, vein) = (hex(&l.top), hex(&l.bottom), hex(&l.vein));
    let fall: Vec<Vec3> = l.autumn.iter().map(|c| hex(c)).collect();
    let count = leaves.len();
    for (i, q) in leaves.iter().enumerate() {
        // what lies on top is lighter
        let layer = i as f32 / count as f32;
        draw(&mut p, l, q, |t, s, edge| {
            let mut base = bottom.lerp(top, (0.3 + 0.5 * layer + q.tone * 0.25).clamp(0.0, 1.0));
            // the edge turns first
            if !fall.is_empty() { base = base.lerp(fall[q.seed as usize % fall.len()] * (0.8 + 0.3 * layer), (0.55 + 0.45 * (q.seed / 7 % 10) as f32 / 10.0 + 0.3 * edge).min(1.0)) }
            let warm = vec3(1.16, 1.02, 0.72);
            let mut c = base * Vec3::ONE.lerp(warm, q.warm * q.warm * l.vary * 2.2) * (1.0 + q.tone * l.vary * 0.6);
            // veins run from the middle to the lobes
            let mid = smoothstep(0.022, 0.006, s.abs());
            let side = ((t - s.abs() * 0.75) * (l.lobes.max(4) as f32) * 1.0 + 0.62).fract();
            let ribs = smoothstep(0.075, 0.02, (side - 0.5).abs()) * smoothstep(0.98, 0.5, edge) * 0.55;
            c = c.lerp(vein, (mid * 0.75).max(ribs * 0.5));
            // darker towards the stalk, a light rim
            c * (0.8 + 0.24 * smoothstep(0.0, 0.5, t)) * (1.0 + 0.1 * smoothstep(0.8, 1.0, edge))
        });
    }
    if snow {
        // it lies on what is above, in patches with a soft edge
        for y in 0..n { for x in 0..n {
            let c = p.color[y * n + x];
            if c.w == 0.0 { continue }
            let at = vec2(x as f32, y as f32) / n as f32;
            let lies = smoothstep(0.38, 0.5, crate::paint::clouds(at, [9, 9], 4, seed as u32 + 90) + 0.1);
            let light = 0.9 + 0.1 * (c.truncate().element_sum() / 1.2).min(1.0);
            p.color[y * n + x] = c.truncate().lerp(vec3(0.93, 0.95, 0.98) * light, lies * 0.95).extend(c.w);
        } }
    }
    p.half()
}
struct Needle { foot: Vec2, angle: f32, len: f32, wide: f32, tone: f32 }
fn draw(p: &mut Picture, l: &Leaf, q: &Placed, paint: impl Fn(f32, f32, f32) -> Vec3) {
    let n = p.w as f32;
    let (dir, across) = (Vec2::from_angle(q.angle), Vec2::from_angle(q.angle + PI / 2.0));
    // a leaf that is rolled away shows less of its width
    let narrow = q.roll.cos().max(0.35);
    let stalk = 0.12;
    let reach = q.len * (1.0 + stalk) + 0.02;
    let mid = q.foot + dir * reach / 2.0;
    let half = reach * 0.75;
    let bend = ((q.seed % 1000) as f32 / 1000.0 - 0.5) * 0.35;
    let (x0, x1) = (((mid.x - half) * n).max(0.0) as usize, ((mid.x + half) * n).min(n - 1.0) as usize);
    let (y0, y1) = (((1.0 - mid.y - half) * n).max(0.0) as usize, ((1.0 - mid.y + half) * n).min(n - 1.0) as usize);
    for y in y0..=y1 { for x in x0..=x1 {
        let at = vec2((x as f32 + 0.5) / n, 1.0 - (y as f32 + 0.5) / n) - q.foot;
        let (mut t, mut s) = (at.dot(dir) / q.len - stalk, at.dot(across) / q.len);
        s -= bend * (t + stalk) * (t + stalk);
        s /= narrow;
        let i = y * p.w + x;
        let w = outline(l, t);
        let thin = t < 0.02 && t > -stalk && s.abs() < 0.014 / narrow;
        if s.abs() <= w || thin {
            let edge = if thin { 0.0 } else { s.abs() / w.max(1e-4) };
            t = t.max(0.0);
            let c = paint(t, s, edge);
            // two halves that fold up, a tip that hangs, all of it rolled
            let fold = -s.signum() * (0.34 + 0.2 * edge) * smoothstep(0.0, 0.03, s.abs());
            let local = vec3(fold + q.roll.sin() * 0.8, 0.3 * (t - 0.4), 1.0);
            let flat = across * local.x + dir * local.y;
            p.color[i] = c.extend(1.0);
            p.normal[i] = flat.extend(1.0).normalize();
        } else {
            // shade on what lies under it
            let off = (s.abs() - w.max(0.0)) * q.len;
            let near = if (0.0..1.0).contains(&t) { off } else { 1.0 };
            let wide = q.len * 0.1;
            if near < wide && p.color[i].w > 0.0 { let c = p.color[i]; p.color[i] = (c.truncate() * lerp(0.74, 1.0, near / wide)).extend(c.w) }
        }
    } }
}
fn stroke(p: &mut Picture, a: Vec2, b: Vec2, w: f32, c: Vec3) {
    let n = p.w as f32;
    let (lo, hi) = (a.min(b) - w * 2.0, a.max(b) + w * 2.0);
    let d = b - a;
    for y in ((1.0 - hi.y) * n).max(0.0) as usize..=((1.0 - lo.y) * n).clamp(0.0, n - 1.0) as usize {
        for x in (lo.x * n).max(0.0) as usize..=(hi.x * n).clamp(0.0, n - 1.0) as usize {
            let q = vec2((x as f32 + 0.5) / n, 1.0 - (y as f32 + 0.5) / n);
            let t = ((q - a).dot(d) / d.length_squared()).clamp(0.0, 1.0);
            let off = q - a - d * t;
            let s = off.length() / w;
            if s < 1.0 {
                let i = y * p.w + x;
                let side = off / w;
                p.color[i] = (c * (0.75 + 0.35 * (1.0 - s))).extend(1.0);
                p.normal[i] = vec3(side.x, side.y, (1.0 - s * s).sqrt() + 0.2).normalize();
            }
        }
    }
}
