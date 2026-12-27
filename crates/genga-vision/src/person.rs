//! The joints of a standing person, goblin or robot from the shape alone: arms away from the body, legs apart.
//! Seen from the front the figure falls apart into legs, arms and head; the depth from both sides puts the
//! joints into the middle.

use crate::{joints::*, views::*, *};
use genga_core::*;
use genga_geo::limbs::Skin;
use std::collections::BinaryHeap;

/// Rows of the drawing for the height of the figure.
const ROWS: usize = 420;

/// The figure seen from the front, straight: what is filled, and how deep. x to its left, rows count up from the ground.
struct Front {
    wide: usize,
    high: usize,
    /// metres per pixel
    px: f32,
    /// surface to the front and to the back, in metres; front is -Y
    near: Vec<f32>,
    far: Vec<f32>,
}
type Run = (usize, usize);
impl Front {
    fn new(b: &Body, place: &Affine3A, half: f32, height: f32) -> Front {
        let px = height / ROWS as f32;
        let (wide, high) = ((half * 2.0 / px).ceil() as usize + 5 | 1, ROWS + 4);
        let deep = 4.0 * b.bounds.radius();
        let look = |sign: f32| {
            // in the space of the figure the camera stands at -Y (or +Y) and looks at its middle
            let turn = look_rotation(Vec3::Y * sign);
            let at = vec3(0.0, -sign * deep, (high as f32 / 2.0 - 2.0) * px);
            let eye = Eye { view: (*place * Affine3A::from_rotation_translation(turn, at)).inverse(), focal: 1.0 / px, flat: true, size: glam::uvec2(wide as u32, high as u32) };
            draw(b, &eye, [0; 3]).depth
        };
        let (a, z) = (look(1.0), look(-1.0));
        let mut out = Front { wide, high, px, near: vec![f32::NAN; wide * high], far: vec![f32::NAN; wide * high] };
        for r in 0..high {
            for c in 0..wide {
                let line = (high - 1 - r) * wide;
                let (n, f) = (a[line + c], z[line + wide - 1 - c]);
                if n.is_finite() && f.is_finite() && deep - f >= n - deep - px {
                    out.near[r * wide + c] = n - deep;
                    out.far[r * wide + c] = deep - f;
                }
            }
        }
        out
    }
    fn on(&self, r: usize, c: usize) -> bool {
        r < self.high && c < self.wide && self.near[r * self.wide + c].is_finite()
    }
    fn x(&self, c: f32) -> f32 {
        (c + 0.5 - self.wide as f32 / 2.0) * self.px
    }
    fn z(&self, r: f32) -> f32 {
        (r + 0.5 - 2.0) * self.px
    }
    fn column(&self, x: f32) -> usize {
        (x / self.px + self.wide as f32 / 2.0).clamp(0.0, self.wide as f32 - 1.0) as usize
    }
    fn row(&self, z: f32) -> usize {
        (z / self.px + 2.0).clamp(0.0, self.high as f32 - 1.0) as usize
    }
    /// Filled stretches of a row; a gap of one pixel is none.
    fn runs(&self, r: usize) -> Vec<Run> {
        let mut out: Vec<Run> = vec![];
        for c in (0..self.wide).filter(|c| self.on(r, *c)) {
            match out.last_mut() {
                Some(l) if c <= l.1 + 1 => l.1 = c + 1,
                _ => out.push((c, c + 1)),
            }
        }
        out.retain(|r| r.1 - r.0 > 1);
        out
    }
    /// Middle of the depth over the inner half of a stretch.
    fn deep(&self, r: usize, run: Run) -> Option<f32> {
        let q = (run.1 - run.0) / 4;
        middle((run.0 + q..run.1 - q).filter(|c| self.on(r, *c)).map(|c| (self.near[r * self.wide + c] + self.far[r * self.wide + c]) / 2.0).collect())
    }
    /// From the foremost to the hindmost place of a stretch.
    fn reach(&self, r: usize, run: Run) -> (f32, f32) {
        (run.0..run.1).filter(|c| self.on(r, *c)).fold((f32::MAX, f32::MIN), |a, c| (a.0.min(self.near[r * self.wide + c]), a.1.max(self.far[r * self.wide + c])))
    }
}
fn middle(mut v: Vec<f32>) -> Option<f32> {
    v.retain(|x| x.is_finite());
    v.sort_by(f32::total_cmp);
    (!v.is_empty()).then(|| v[v.len() / 2])
}
#[derive(PartialEq)]
struct Next(f32, usize);
impl Eq for Next {}
impl Ord for Next {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}
impl PartialOrd for Next {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
/// Ways inside of the silhouette from one pixel, in pixels, and where each came from.
fn walk(f: &Front, open: &[bool], from: usize) -> (Vec<f32>, Vec<usize>) {
    let mut d = vec![f32::INFINITY; open.len()];
    let mut back = vec![usize::MAX; open.len()];
    let mut heap = BinaryHeap::from([Next(0.0, from)]);
    d[from] = 0.0;
    while let Some(Next(k, i)) = heap.pop() {
        if k > d[i] {
            continue;
        }
        let (r, c) = ((i / f.wide) as isize, (i % f.wide) as isize);
        // straight, diagonal and knight's moves: a circle stays nearly round
        for (y, x, l) in STEPS {
            let (r, c) = (r + y, c + x);
            if r < 0 || c < 0 || r >= f.high as isize || c >= f.wide as isize {
                continue;
            }
            let o = r as usize * f.wide + c as usize;
            if open[o] && k + l < d[o] {
                (d[o], back[o]) = (k + l, i);
                heap.push(Next(k + l, o));
            }
        }
    }
    (d, back)
}
const STEPS: [(isize, isize, f32); 16] = [
    (0, 1, 1.0), (1, 0, 1.0), (0, -1, 1.0), (-1, 0, 1.0), (1, 1, 1.414), (1, -1, 1.414), (-1, 1, 1.414), (-1, -1, 1.414),
    (1, 2, 2.236), (2, 1, 2.236), (-1, 2, 2.236), (-2, 1, 2.236), (1, -2, 2.236), (2, -1, 2.236), (-1, -2, 2.236), (-2, -1, 2.236),
];

struct Leg {
    hip: Vec3,
    knee: Vec3,
    ankle: Vec3,
    toe: Vec3,
    heel: Vec3,
}
struct Arm {
    shoulder: Vec3,
    elbow: Vec3,
    wrist: Vec3,
    tip: Vec3,
    /// half the width of the upper arm
    radius: f32,
}

/// No joints yet, looking to -Y: somebody else will say where they are.
pub fn nothing(b: &Body) -> Joints {
    Joints { at: vec![None; POINTS], face: None, front: Vec3::NEG_Y, sure: 0.5, symmetric: false, halves: halves(b).filter(|h| h.1.y.abs() < 0.01).map(|h| h.0) }
}

/// How sure a joint is that nobody can see, such as the knees below a robe.
pub const GUESSED: f32 = 0.35;

/// Find the joints. The figure stands upright; its front is -Y unless its feet point the other way.
pub fn shape(b: &Body) -> Result<Joints> {
    let (_, bvh) = surface(b);
    let all: Vec<Vec3> = b.parts.iter().flat_map(|p| p.at.iter().copied()).collect();
    if all.is_empty() || b.bounds.size().z < 1e-5 {
        return Err(Error::invalid("there is no surface to look at"));
    }
    let halves = halves(b).filter(|(_, n)| {
        // a person is wider than deep
        let reach = |d: Vec3| { let (lo, hi) = all.iter().map(|p| p.dot(d)).fold((f32::MAX, f32::MIN), |a, x| (a.0.min(x), a.1.max(x))); hi - lo };
        reach(*n) > 0.8 * reach(vec3(-n.y, n.x, 0.0))
    });
    let mut front = halves.map_or(Vec3::NEG_Y, |(_, n)| vec3(-n.y, n.x, 0.0));
    if front.y > 0.01 || front.y.abs() <= 0.01 && front.x < 0.0 {
        front = -front;
    }
    let center = halves.map_or(b.bounds.center(), |h| h.0).with_z(b.bounds.min.z);
    let height = b.bounds.size().z;
    for turned in [false, true] {
        let front = if turned { -front } else { front };
        let place = Affine3A::from_rotation_translation(Quat::from_rotation_z(front.x.atan2(-front.y)), center);
        let to = place.inverse();
        let half = all.iter().map(|p| to.transform_point3(*p).x.abs()).fold(0.0, f32::max);
        let f = Front::new(b, &place, half, height);
        let ray = |p: Vec3, d: Vec3| bvh.ray(place.transform_point3(p), place.transform_vector3(d), height * 2.0).map(|h| to.transform_point3(h.position));
        let (mut legs, crotch, seen) = match legs(&f, &ray) {
            Ok((l, c)) => (l, c, true),
            Err(e) => { let Some(l) = covered(&f, 0.52) else { return Err(e) }; (l, 0.2 * height, false) }
        };
        // toes reach farther from the ankle than the heel
        let ahead: f32 = legs.iter().map(|l| (l.ankle.y - l.toe.y) - (l.heel.y - l.ankle.y)).sum();
        if seen && ahead < -0.02 * height && !turned {
            continue;
        }
        let arms = arms(&f, &legs, crotch)?;
        let shoulder = (arms[0].shoulder.z + arms[1].shoulder.z) / 2.0;
        if !seen {
            // grown up or with a big head: the legs are as long as the shoulders say
            legs = covered(&f, 0.62 * shoulder / height).unwrap_or(legs);
        }
        // a skirt or armour may hide how high the legs go
        if legs[0].hip.z < 0.5 * shoulder { lift_hips(&mut legs, 0.5 * shoulder); }
        return Ok(put_together(b, &f, &place, front, halves.map(|h| h.0), legs, arms, seen));
    }
    unreachable!("the second way round is always taken")
}

fn legs(f: &Front, ray: &dyn Fn(Vec3, Vec3) -> Option<Vec3>) -> Result<([Leg; 2], f32)> {
    let apart = || Error::invalid("the legs are not apart");
    let high = ROWS as f32;
    let rows: Vec<Vec<Run>> = (0..f.high).map(|r| f.runs(r)).collect();
    // the gap between the legs: the highest one that starts near the ground, close to the middle
    let mid = f.wide as f32 / 2.0;
    let gap_in = |r: usize, near: f32, most: f32| rows[r].windows(2).map(|w| (w[0].1, w[1].0)).filter(|g| (g.0 as f32 - most..=g.1 as f32 + most).contains(&near)).min_by(|a, b| ((a.0 + a.1) as f32 / 2.0 - near).abs().total_cmp(&((b.0 + b.1) as f32 / 2.0 - near).abs()));
    let mut best: Option<Vec<(usize, Run)>> = None;
    let mut r = 2 + (0.01 * high) as usize;
    while r < 2 + (0.25 * high) as usize {
        let Some(g) = gap_in(r, mid, 0.05 * high) else { r += 1; continue };
        let mut list = vec![(r, g)];
        let mut at = (g.0 + g.1) as f32 / 2.0;
        for q in r + 1..f.high {
            let Some(g) = gap_in(q, at, 0.01 * high) else { break };
            at = (g.0 + g.1) as f32 / 2.0;
            list.push((q, g));
        }
        r += list.len() + 1;
        if best.as_ref().is_none_or(|b| b.len() < list.len()) {
            best = Some(list);
        }
    }
    let gap = best.filter(|g| g.len() as f32 > 0.04 * high).ok_or_else(apart)?;
    let (low, top) = (gap[0].0, gap.last().unwrap().0);
    // the leg is the stretch beside the gap; a hand that touches it does not count
    let side = |s: usize| -> Vec<(usize, Run)> {
        let l: Vec<(usize, Run)> = gap.iter().filter_map(|(r, g)| rows[*r].iter().find(|x| if s == 0 { x.0 == g.1 } else { x.1 == g.0 }).map(|x| (*r, *x))).collect();
        let w = middle(l.iter().map(|x| (x.1.1 - x.1.0) as f32).collect()).unwrap_or(1.0) * 1.7;
        l.into_iter().map(|(r, x)| (r, if (x.1 - x.0) as f32 <= w { x } else if s == 0 { (x.0, x.0 + w as usize) } else { (x.1 - w as usize, x.1) })).collect()
    };
    let sides = [side(0), side(1)];
    let line = |l: &[(usize, Run)], r: f32| -> Vec3 {
        let i = l.iter().position(|x| x.0 as f32 >= r).unwrap_or(l.len() - 1);
        let n = &l[i.saturating_sub(3)..(i + 4).min(l.len())];
        let c = n.iter().map(|x| (x.1.0 + x.1.1) as f32 / 2.0 - 0.5).sum::<f32>() / n.len() as f32;
        vec3(f.x(c), middle(n.iter().filter_map(|x| f.deep(x.0, x.1)).collect()).unwrap_or(0.0), f.z(r))
    };
    // aprons and coats hide the place where the legs meet: look up from between them
    let seen = f.z(top as f32);
    let start = (line(&sides[0], low as f32 + 0.3 * (top - low) as f32) + line(&sides[1], low as f32 + 0.3 * (top - low) as f32)) / 2.0;
    let over = middle([-0.02, 0.0, 0.02].iter().filter_map(|y| ray(start + Vec3::Y * *y * high * f.px, Vec3::Z)).map(|p| p.z).collect()).unwrap_or(seen);
    let crotch = if over > seen && over < 0.62 * high * f.px { over } else { seen };
    let mut out = vec![];
    for l in &sides {
        if l.len() < 4 {
            return Err(apart());
        }
        // the foot: from the ground up to where it is hardly deeper than the shin
        let first = l[0].0;
        let own = |r: usize| -> Option<Run> {
            if let Some(x) = l.iter().find(|x| x.0 == r) { return Some(x.1) }
            // below the gap the feet touch: half of it each
            let m = l[0].1;
            let q = (m.0 + m.1) / 2;
            rows[r].iter().find(|x| (x.0..x.1).contains(&q)).map(|x| if std::ptr::eq(l, &sides[0]) { (x.0.max(gap[0].1.0), x.1) } else { (x.0, x.1.min(gap[0].1.1)) })
        };
        let deep = |r: usize| own(r).map(|x| f.reach(r, x)).filter(|x| x.1 > x.0);
        let up = |z: f32| 2 + (z * high) as usize;
        let foot = (2..up(0.08)).filter_map(deep).map(|d| d.1 - d.0).fold(0.0, f32::max);
        let shin = middle((up(0.12)..up(0.2)).filter_map(deep).map(|d| d.1 - d.0).collect()).unwrap_or(foot * 0.5);
        let instep = if foot > 1.25 * shin {
            {
                let long = |r: usize| deep(r).map_or(0.0, |d| d.1 - d.0);
                let most = (2..up(0.08)).max_by(|a, b| long(*a).total_cmp(&long(*b))).unwrap_or(2);
                (most..up(0.2)).find(|r| long(*r) < shin + 0.4 * (foot - shin)).unwrap_or(up(0.05))
            }
        } else {
            up(0.05)
        };
        let ankle_row = (2.0 + 0.85 * (instep as f32 - 2.0) + 0.025 * high).clamp(up(0.05) as f32, up(0.14) as f32);
        let ankle = line(l, (instep as f32 + 0.015 * high).max(first as f32)).with_z(f.z(ankle_row));
        let sole = (2..(instep.max(5))).filter_map(deep).fold((f32::MAX, f32::MIN), |a, d| (a.0.min(d.0), a.1.max(d.1)));
        let sole = if sole.0 < sole.1 { sole } else { (ankle.y - 0.1 * high * f.px, ankle.y + 0.03 * high * f.px) };
        // where the foremost places of the foot are
        let tip: Vec<f32> = (2..instep.max(5)).filter_map(|r| own(r).map(|x| (r, x))).flat_map(|(r, x)| (x.0..x.1).map(move |c| (r, c))).filter(|(r, c)| f.on(*r, *c) && f.near[r * f.wide + c] < sole.0 + 0.15 * (sole.1 - sole.0)).map(|(_, c)| f.x(c as f32)).collect();
        let toe = vec3(middle(tip).unwrap_or(ankle.x), sole.0 + 0.1 * (sole.1 - sole.0), f.z(2.0 + 0.3 * (instep as f32 - 2.0)));
        let heel = vec3(ankle.x, sole.1, f.z(3.0));
        // the thigh: just below the place where the legs meet
        let thigh = line(l, top as f32 - 0.04 * high);
        let thick = middle(l.iter().rev().take(12).map(|x| (x.1.1 - x.1.0) as f32 * f.px).collect()).unwrap_or(0.1 * high * f.px).min(0.16 * high * f.px);
        let low_thigh = thigh.z.max(ankle.z + 1e-4);
        // on upwards the leg leans on as below, but not past the middle of the thigh
        let hip = vec3(thigh.x * 0.95, thigh.y, crotch + 0.55 * thick);
        let half = ankle.z + 0.5 * (hip.z - ankle.z);
        let knee = if half < low_thigh { line(l, f.row(half) as f32).with_z(half) } else { ankle.lerp(hip, 0.5) };
        out.push(Leg { hip, knee, ankle, toe, heel });
    }
    let r = out.pop().unwrap();
    let mut out = [out.pop().unwrap(), r];
    let hips = (out[0].hip.z + out[1].hip.z) / 2.0;
    lift_hips(&mut out, hips);
    Ok((out, crotch))
}
/// Legs below a robe or a long coat: hips from the width at their height, feet from what stands on the ground left and
/// right, knees halfway.
fn covered(f: &Front, hips: f32) -> Option<[Leg; 2]> {
    let size = ROWS as f32 * f.px;
    let c = f.wide / 2;
    let r = f.row(hips * size);
    let run = f.runs(r).into_iter().min_by_key(|x| if (x.0..x.1).contains(&c) { 0 } else { x.0.abs_diff(c).min(x.1.abs_diff(c)) })?;
    let (mid, half) = (f.x((run.0 + run.1) as f32 / 2.0 - 0.5), ((run.1 - run.0) as f32 * f.px * 0.25).min(0.1 * size));
    let hip_y = f.deep(r, run)?;
    let leg = |sign: f32| -> Option<Leg> {
        let ground: Vec<(usize, usize)> = (2..f.row(0.035 * size)).flat_map(|r| (0..f.wide).map(move |c| (r, c))).filter(|(r, c)| f.on(*r, *c) && (f.x(*c as f32) - mid) * sign > 0.0).collect();
        let x = middle(ground.iter().map(|q| f.x(q.1 as f32)).collect())?;
        let (near, far) = ground.iter().fold((f32::MAX, f32::MIN), |a, (r, c)| (a.0.min(f.near[r * f.wide + c]), a.1.max(f.far[r * f.wide + c])));
        let hip = vec3(mid + half * sign, hip_y, hips * size);
        let ankle = vec3(x, near + 0.65 * (far - near), 0.06 * size);
        Some(Leg { hip, knee: ankle.lerp(hip, 0.5), ankle, toe: vec3(x, near + 0.1 * (far - near), 0.015 * size), heel: vec3(x, far, 0.004 * size) })
    };
    Some([leg(1.0)?, leg(-1.0)?])
}
fn lift_hips(l: &mut [Leg; 2], z: f32) {
    for l in l {
        l.hip.z = z;
        let half = (l.ankle.z + z) / 2.0;
        l.knee = l.knee.with_z(half);
    }
}

fn arms(f: &Front, legs: &[Leg; 2], crotch: f32) -> Result<[Arm; 2]> {
    let high = ROWS as f32;
    let mut open: Vec<bool> = f.near.iter().map(|x| x.is_finite()).collect();
    // without the legs: below the crotch only what lies outside of them
    let edge = |s: usize, z: f32| {
        let l = &legs[s];
        let k = ((z - l.ankle.z) / (l.hip.z - l.ankle.z)).clamp(0.0, 1.0);
        l.ankle.x + (l.hip.x - l.ankle.x) * k
    };
    for r in 0..f.row(crotch) {
        for x in f.runs(r) {
            let (a, b) = (edge(1, f.z(r as f32)), edge(0, f.z(r as f32)));
            if f.x(x.0 as f32) < b && f.x(x.1 as f32) > a {
                (x.0..x.1).for_each(|c| open[r * f.wide + c] = false);
            }
        }
    }
    let r0 = f.row(crotch) + (0.04 * high) as usize;
    let c0 = f.wide / 2;
    let Some(start) = (0..f.wide / 4).flat_map(|k| [c0 + k, c0 - k]).map(|c| r0 * f.wide + c).find(|i| open[*i]) else { return Err(Error::invalid("there is no body above the legs")) };
    let (d, back) = walk(f, &open, start);
    let mut out = vec![];
    for s in 0..2 {
        let sign = [1.0, -1.0][s];
        let far = |i: usize| f.x((i % f.wide) as f32) * sign;
        let on = |i: usize| d[i].is_finite() && far(i) > 0.04 * high * f.px;
        let most = (0..d.len()).filter(|i| on(*i)).map(far).fold(0.0, f32::max);
        // the ends that stick out: hands, ears, corners of a coat, tails of hair. A hand is far out, at the end of
        // something long and thin, and lower than an ear
        let near = (0.05 * high) as isize;
        let end = |i: usize| {
            let (r, c) = ((i / f.wide) as isize, (i % f.wide) as isize);
            (-near..=near).all(|y| (-near..=near).all(|x| {
                let (r, c) = (r + y, c + x);
                r < 0 || c < 0 || r >= f.high as isize || c >= f.wide as isize || !d[r as usize * f.wide + c as usize].is_finite() || d[r as usize * f.wide + c as usize] <= d[i]
            }))
        };
        let tips: Vec<usize> = (0..d.len()).filter(|i| on(*i) && far(*i) > 0.55 * most && d[*i] > 0.3 * high).filter(|i| end(*i)).collect();
        // a hand hangs below the shoulder or farther out; what comes back to the face is a whisker, a brim, hair
        let inward = |r: &Rings| (r[r.len() - 1].0.x - r[0].0.x) * sign > 0.05 * high * f.px;
        // an arm is about as long as the way from the shoulder to the crotch; hair, ears and tails are not
        let odd = |r: &Rings| {
            let (hand, end) = (r[0].0, r[r.len() - 1].0);
            let up = end.z - crotch;
            // nobody has the shoulders at the top of the head: that is the brim of a hat
            if up < 0.1 * high * f.px || up > 0.78 * (high * f.px - crotch) || inward(r) { return f32::MAX }
            (r.windows(2).map(|w| w[0].0.distance(w[1].0)).sum::<f32>().max(hand.distance(end)) / up / 1.2).ln().abs()
        };
        let raw = tips.into_iter().filter_map(|t| free(f, &open, &back, t, start)).map(|r| (odd(&r), r)).filter(|r| r.0 < 0.8).min_by(|a, b| a.0.total_cmp(&b.0)).map(|r| r.1).or_else(|| hanging(f, sign).filter(|r| !inward(r)));
        let raw = raw.ok_or_else(|| Error::invalid(format!("the {} arm does not stand away from the body", ["left", "right"][s])))?;
        out.push(joints_of(f, raw, sign));
    }
    let r = out.pop().unwrap();
    Ok([out.pop().unwrap(), r])
}
/// Middles of the arm from the finger tips to where it joins the body, with width and depth.
type Rings = Vec<(Vec3, f32, f32)>;

/// An arm with air all around it: ring by ring back from the hand, along the way to the body.
fn free(f: &Front, open: &[bool], back: &[usize], tip: usize, start: usize) -> Option<Rings> {
    const STEP: f32 = 4.0;
    let high = ROWS as f32;
    let (e, _) = walk(f, open, tip);
    let mut way = vec![tip];
    while let Some(p) = way.last().map(|i| back[*i]).filter(|p| *p != usize::MAX) {
        way.push(p);
    }
    let mut rings: Rings = vec![];
    let mut seen = vec![u32::MAX; e.len()];
    for k in 0..(e[start] / STEP) as u32 {
        let level = |i: usize| e[i].is_finite() && (e[i] / STEP) as u32 == k;
        let Some(first) = way.iter().copied().find(|i| level(*i)) else { continue };
        let mut list = vec![first];
        seen[first] = k;
        let mut i = 0;
        while i < list.len() {
            let (r, c) = (list[i] / f.wide, list[i] % f.wide);
            for y in r.saturating_sub(1)..(r + 2).min(f.high) {
                for x in c.saturating_sub(1)..(c + 2).min(f.wide) {
                    let o = y * f.wide + x;
                    if seen[o] != k && level(o) { seen[o] = k; list.push(o); }
                }
            }
            i += 1;
        }
        let n = list.len() as f32;
        let (c, r) = list.iter().fold((0.0, 0.0), |a, i| (a.0 + (i % f.wide) as f32 / n, a.1 + (i / f.wide) as f32 / n));
        let y = middle(list.iter().map(|i| (f.near[*i] + f.far[*i]) / 2.0).collect()).unwrap_or(0.0);
        let (lo, hi) = list.iter().fold((f32::MAX, f32::MIN), |a, i| (a.0.min(f.near[*i]), a.1.max(f.far[*i])));
        rings.push((vec3(f.x(c), y, f.z(r)), n / STEP * f.px, hi - lo));
    }
    let least = (0.17 * high / STEP) as usize;
    let base = (least..rings.len().saturating_sub(2)).find(|k| {
        let old = middle(rings[k.saturating_sub(10)..*k].iter().map(|r| r.1).collect()).unwrap_or(f32::MAX);
        let wide = rings[*k..].iter().take(9).map(|r| r.1).fold(0.0, f32::max);
        rings[*k + 1].1 > 1.45 * old && rings[*k + 2].1 > 1.45 * old && wide > (2.0 * old).max(0.13 * high * f.px)
    })?;
    rings.truncate(base);
    let thin = middle(rings.iter().map(|r| r.1).collect())? < 0.17 * high * f.px
        // the brim of a hat, a cape, a wing: as deep as it is long
        && middle(rings.iter().map(|r| r.2).collect())? < 0.7 * base as f32 * STEP * f.px;
    (thin && base as f32 * STEP < 0.62 * high).then_some(rings)
}
/// An arm that hangs close to the body: only its outer side is sure. How fast the depth grows there says how thick
/// it is.
fn hanging(f: &Front, sign: f32) -> Option<Rings> {
    let high = ROWS as f32;
    let step = (0.01 * high) as usize;
    let edge = |r: usize| -> Option<usize> { if sign > 0.0 { (0..f.wide).rev().find(|c| f.on(r, *c)) } else { (0..f.wide).find(|c| f.on(r, *c)) } };
    let out = |r: usize| edge(r).map_or(0.0, |c| f.x(c as f32) * sign);
    let up = |z: f32| 2 + (z * high) as usize;
    // a hand sticks out farther than what is below it, and from there on it goes up. A skirt and a sleeve do so as
    // well: the highest place from which it is still an arm's length to the shoulder
    (up(0.12)..up(0.62)).rev().filter(|r| out(*r) - out(r - 3 * step) > 0.018 * high * f.px && (0..18).all(|k| out(r + k * step) > out(r - 3 * step) + 0.01 * high * f.px)).find_map(|first| {
        // the very end of the hand: where it starts to stick out
        let first = (first - 3 * step..=first).find(|r| out(*r) - out(first - 3 * step) > 0.008 * high * f.px).unwrap_or(first);
        let inset = (0.012 * high).max(2.0);
        let mut raw: Vec<(usize, f32, f32, f32)> = vec![];
        for r in (first..f.high).step_by(2) {
            let Some(c) = edge(r) else { break };
            // the brim of a hat over the shoulder
            if raw.len() > 30 && out(r) > raw[raw.len() - 1].1 + 0.05 * high * f.px { break; }
            let x = (c as f32 - sign * inset) as usize;
            if !f.on(r, x) { continue; }
            let (a, b) = (f.near[r * f.wide + x], f.far[r * f.wide + x]);
            let (half, d) = ((b - a) / 2.0, inset * f.px);
            raw.push((r, out(r), (a + b) / 2.0, (half * half + d * d) / (2.0 * d)));
            // over the shoulder the outline runs in quickly
            let n = raw.len();
            if n > 30 && raw[n - 9].1 - raw[n - 1].1 > 1.3 * 16.0 * f.px { raw.truncate(n - 8); break; }
            // or slowly, over a hood
            if n > 30 && out(r) < 0.7 * raw.iter().map(|q| q.1).fold(0.0, f32::max) { break; }
        }
        // the shoulder is the corner of the outline between hand and neck; a hood goes on above it
        if raw.len() > 30 {
            let at = |i: usize| vec2(raw[i].1, f.z(raw[i].0 as f32));
            let (from, d) = (at(0), (at(raw.len() - 1) - at(0)).normalize_or_zero());
            let off = |i: usize| { let q = at(i) - from; q.x * d.y - q.y * d.x };
            let k = (raw.len() / 2..raw.len()).max_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap();
            if off(k) > 0.015 * high * f.px { raw.truncate(k + 5); }
        }
        // so flat is no arm: a skirt, the brim of a hat
        if middle(raw.iter().map(|q| q.3).collect())? > 0.22 * high * f.px { return None; }
        // where the arm lies on the ribs both look like one flat thing: no arm is thicker than this
        raw.iter_mut().for_each(|q| q.3 = q.3.clamp(0.018 * high * f.px, 0.045 * high * f.px));
        let line: Rings = (0..raw.len()).map(|i| {
            let near = &raw[i.saturating_sub(7)..(i + 8).min(raw.len())];
            let r = middle(near.iter().map(|q| q.3).collect()).unwrap();
            let x = middle(near.iter().map(|q| q.1).collect()).unwrap() - r;
            (vec3(x * sign, middle(near.iter().map(|q| q.2).collect()).unwrap(), f.z(raw[i].0 as f32)), 2.0 * r, 2.0 * r)
        }).collect();
        let long = line.first()?.0.distance(line.last()?.0);
        (0.22..0.55).contains(&(long / (high * f.px))).then_some(line)
    })
}
/// Shoulder, elbow, wrist on the middle line of an arm.
fn joints_of(f: &Front, rings: Rings, sign: f32) -> Arm {
    let high = ROWS as f32;
    let base = rings.len();
    let size = high * f.px;
    let back = |share: f32| ((base as f32 * share) as usize).max(3).min(base - 1);
    let radius = middle(rings[base - back(0.12)..].iter().map(|r| r.1).collect()).unwrap_or(0.05 * size) / 2.0;
    // on into the shoulder until its rounding is as far away as the arm is thick
    let from = rings[base - 1].0;
    let along = (from - rings[base - 1 - back(0.12)].0).normalize_or(Vec3::Z);
    let mut shoulder = from;
    for _ in 0..(radius * (0.8 + 1.7 * along.z.abs()) / f.px) as usize {
        let c = f.column(shoulder.x);
        let above = (f.row(shoulder.z)..f.high).take_while(|r| f.on(*r, c) || f.on(*r + 1, c)).count() as f32 * f.px;
        if above <= 1.05 * radius || shoulder.x * sign < 0.03 * size { break; }
        shoulder += along * f.px;
    }
    let up = |x: f32, z: f32| { let c = f.column(x); (f.row(z)..f.high).take_while(|r| f.on(*r, c) || f.on(*r + 1, c)).count() as f32 * f.px };
    if (from - rings[0].0).normalize_or_zero().z.abs() > 0.3 {
        // where the outline turns from the neck down to the arm: the joint lies inside of that corner. From outside in;
        // where the outline jumps up there is an ear, hair or the head above
        let find = |from_x: f32, to_x: f32, z: &dyn Fn(f32) -> f32| {
            let (mut best, mut last) = (None::<(f32, f32)>, f32::MAX);
            for i in (0..((to_x - from_x) / f.px).max(0.0) as usize).rev() {
                let x = from_x + i as f32 * f.px;
                if x <= 0.03 * size { break; }
                let above = up(x * sign, z(x));
                if above <= 0.0 || above >= 4.5 * radius { continue; }
                let top = z(x) + above;
                if top > last + 1.4 * radius { break; }
                last = top;
                if best.is_none_or(|b| x + top > b.0 + b.1) { best = Some((x, top)); }
            }
            best
        };
        let edge = from.x * sign + 1.2 * radius;
        let corner = find(from.x * sign - 2.5 * radius, edge, &|_| from.z);
        // the way in went below a shoulder plate and into the chest: the corner lies farther out and clearly higher
        let on = |x: f32| rings[base / 2..].iter().min_by(|a, b| (a.0.x * sign - x).abs().total_cmp(&(b.0.x * sign - x).abs())).map_or(from.z, |r| r.0.z);
        let higher = find(edge, rings[(base as f32 * 0.7) as usize].0.x * sign, &on).filter(|h| h.1 > corner.map_or(from.z + 0.5 * radius, |c| c.1) + radius);
        let corner = higher.or(corner);
        if let Some((x, z)) = corner {
            // an arm that hangs straight down hangs below its joint
            let least = if (from - rings[0].0).normalize_or_zero().z > 0.9 { from.x * sign - radius } else { 0.0 };
            shoulder.x = sign * (x - 0.9 * radius).max(least).max(0.03 * size);
            shoulder.z = z - 0.95 * radius;
        }
    } else {
        // arms straight out: the joint is where the chest starts below the arm
        let start = f.column(rings[base / 2].0.x);
        let down = |c: usize| { let z = rings.iter().min_by(|a, b| (a.0.x - f.x(c as f32)).abs().total_cmp(&(b.0.x - f.x(c as f32)).abs())).map_or(from.z, |r| r.0.z); (0..=f.row(z)).rev().take_while(|r| f.on(*r, c)).count() as f32 * f.px };
        let columns: Vec<usize> = if sign > 0.0 { (f.wide / 2..start).rev().collect() } else { (start..f.wide / 2).collect() };
        if let Some(c) = columns.into_iter().find(|c| down(*c) > (0.07 * size).max(2.2 * radius)) {
            let x = f.x(c as f32) * sign - 0.3 * radius;
            if (0.03 * size..0.2 * size).contains(&x) { shoulder.x = x * sign; }
        }
        let above = up(shoulder.x, shoulder.z);
        if above < 4.0 * radius { shoulder.z += (above - 1.1 * radius).clamp(0.0, 2.5 * radius); }
    }
    let mut line: Vec<(Vec3, f32)> = vec![(shoulder, 0.0)];
    let out = rings[0].0 - shoulder;
    line.extend(rings.iter().rev().skip_while(|r| (r.0 - shoulder).dot(out) < 0.0).map(|r| (r.0, r.1 + r.2)));
    let mut sum = vec![0.0];
    for w in line.windows(2) { sum.push(sum.last().unwrap() + w[0].0.distance(w[1].0)); }
    let long = *sum.last().unwrap();
    let at = |share: f32| {
        let i = sum.partition_point(|x| *x < share * long).clamp(1, sum.len() - 1);
        line[i - 1].0.lerp(line[i].0, ((share * long - sum[i - 1]) / (sum[i] - sum[i - 1]).max(1e-9)).clamp(0.0, 1.0))
    };
    // the wrist is thin, about three quarters down
    let thick = middle(line[1..].iter().map(|l| l.1).collect()).unwrap_or(1.0).max(1e-9);
    let wrist = (1..line.len()).filter(|i| (0.64..0.85).contains(&(sum[*i] / long))).min_by(|a, b| {
        let cost = |i: usize| line[i].1 / thick + 14.0 * (sum[i] / long - 0.75).powi(2);
        cost(*a).total_cmp(&cost(*b))
    }).map_or(0.75, |i| sum[i] / long);
    // the elbow is where the arm bends, near the middle
    let (a, b) = (shoulder, at(wrist));
    let off = |p: Vec3| { let u = (b - a).normalize_or(Vec3::X); (p - a - u * (p - a).dot(u)).length() };
    let bend = (0..21).map(|i| wrist * (0.42 + 0.01 * i as f32)).max_by(|x, y| off(at(*x)).total_cmp(&off(at(*y)))).filter(|x| off(at(*x)) > 0.05 * a.distance(b));
    let elbow = at(bend.map_or(0.53 * wrist, |x| (x + 0.53 * wrist) / 2.0));
    Arm { shoulder, elbow, wrist: b, tip: rings[0].0, radius }
}

fn put_together(b: &Body, f: &Front, place: &Affine3A, front: Vec3, halves: Option<Vec3>, legs: [Leg; 2], arms: [Arm; 2], seen: bool) -> Joints {
    let mut j = Joints { at: vec![None; POINTS], face: None, front, sure: 0.9, symmetric: false, halves };
    let mut put = |i: usize, p: Vec3, sure: f32| j.at[i] = Some(Spot { at: place.transform_point3(p), sure });
    let size = ROWS as f32 * f.px;
    for s in 0..2 {
        let (l, a) = (&legs[s], &arms[s]);
        for (i, p) in [(at::HIP[s], l.hip), (at::KNEE[s], l.knee), (at::ANKLE[s], l.ankle), (at::BIG_TOE[s], l.toe), (at::SMALL_TOE[s], l.toe), (at::HEEL[s], l.heel), (at::SHOULDER[s], a.shoulder), (at::ELBOW[s], a.elbow), (at::WRIST[s], a.wrist)] {
            put(i, p, if !seen && [at::HIP, at::KNEE, at::ANKLE, at::BIG_TOE, at::SMALL_TOE, at::HEEL].iter().any(|l| l[s] == i) { GUESSED } else { 0.9 });
        }
    }
    // the head: above the narrowest place over the shoulders
    let line = (arms[0].shoulder.z + arms[1].shoulder.z) / 2.0;
    let radius = (arms[0].radius + arms[1].radius) / 2.0;
    let x = (arms[0].shoulder.x + arms[1].shoulder.x) / 2.0;
    let c = f.column(x);
    let run = |r: usize| f.runs(r).into_iter().min_by_key(|x| if (x.0..x.1).contains(&c) { 0 } else { x.0.abs_diff(c).min(x.1.abs_diff(c)) });
    let top = f.z((0..f.high).rev().find(|r| f.on(*r, c)).unwrap_or(f.high - 3) as f32).max(line + 0.05 * size);
    let width = |r: usize| run(r).map_or(f32::MAX, |x| (x.1 - x.0) as f32 * f.px);
    let neck = (f.row(line + 0.8 * radius)..f.row(line + 0.5 * (top - line)).max(f.row(line + 0.8 * radius) + 1)).min_by(|a, b| width(*a).total_cmp(&width(*b))).unwrap_or(f.row(line + 0.3 * (top - line)));
    let skull = middle((neck..f.row(top)).map(width).filter(|w| *w < size).collect()).unwrap_or(0.12 * size);
    let ear = (f.z(neck as f32) + (0.5 * (top - f.z(neck as f32))).min(0.65 * skull)).max(line + 0.25 * (top - line));
    let half = (0.4 * skull).min(0.5 * (top - f.z(neck as f32)));
    let at_ear = f.row(ear) * f.wide + c;
    let (near, far) = (f.near[at_ear], f.far[at_ear]);
    // hair behind the head is not skull
    let (near, deep) = if near.is_finite() { (near, (far - near).min(2.6 * half)) } else { ((legs[0].hip.y + legs[1].hip.y) / 2.0 - half, 2.0 * half) };
    let y = near + 0.55 * deep;
    put(at::EAR[0], vec3(x + half, y, ear), 0.8);
    put(at::EAR[1], vec3(x - half, y, ear), 0.8);
    put(at::NOSE, vec3(x, near, ear - 0.1 * (top - f.z(neck as f32))), 0.8);
    hands(b, place, &arms, &mut j);
    j
}

/// Fingers that stand apart are followed from their tips. A closed lump gets none.
fn hands(b: &Body, place: &Affine3A, arms: &[Arm; 2], j: &mut Joints) {
    let to = place.inverse();
    for (s, arm) in arms.iter().enumerate() {
        let long = arm.wrist.distance(arm.tip);
        let along = (arm.tip - arm.wrist).normalize_or(Vec3::NEG_Z);
        // the skin of the hand and a little of the arm
        let near = |p: Vec3| { let d = (p - arm.wrist).dot(along); d > -0.35 * long && d < 1.7 * long && (p - arm.wrist - along * d).length() < 1.1 * long };
        let (mut at, mut tris) = (vec![], vec![]);
        for p in &b.parts {
            let q: Vec<Vec3> = p.at.iter().map(|p| to.transform_point3(*p)).collect();
            let n = at.len() as u32;
            tris.extend(p.tris.iter().filter(|t| t.iter().all(|v| near(q[*v as usize]))).map(|t| t.map(|i| i + n)));
            at.extend(q);
        }
        if tris.len() < 60 {
            continue;
        }
        let skin = Skin::new(&at, &tris);
        if let Some(h) = fingers(&skin, arm, along, long) {
            h.iter().enumerate().for_each(|(i, p)| j.at[at::HAND[s] + i] = Some(Spot { at: place.transform_point3(*p), sure: 0.8 }));
        }
    }
}
fn fingers(skin: &Skin, arm: &Arm, along: Vec3, long: f32) -> Option<Vec<Vec3>> {
    let depth = |p: Vec3| (p - arm.wrist).dot(along);
    let start: Vec<u32> = (0..skin.at.len() as u32).filter(|v| !skin.near(*v).is_empty() && depth(skin.at[*v as usize]) < 0.0).collect();
    let mut tips: Vec<Vec3> = vec![];
    let mut lines = vec![];
    for (v, _) in skin.tips(&start, 0.22 * long) {
        let p = skin.at[v as usize];
        if depth(p) < 0.3 * long || tips.iter().any(|q| q.distance(p) < 0.1 * long) {
            continue;
        }
        let l = skin.follow(&[v], 0.03 * long, 1.2 * long);
        let k = l.base(4);
        let len = l.at[..=k].windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
        // a finger is longer than thick
        let thick = l.girth[k / 2].max(1e-9) / std::f32::consts::PI;
        if len < 0.18 * long || len < 1.1 * thick {
            continue;
        }
        tips.push(p);
        lines.push((l, k, len));
    }
    if lines.len() != 5 {
        return None;
    }
    // the thumb starts nearest to the wrist
    let root = |i: usize| lines[i].0.at[lines[i].1];
    let thumb = (0..5).min_by(|a, b| depth(root(*a)).total_cmp(&depth(root(*b))))?;
    let mut rest: Vec<usize> = (0..5).filter(|i| *i != thumb).collect();
    let far = *rest.iter().max_by(|a, b| root(**a).distance(root(thumb)).total_cmp(&root(**b).distance(root(thumb))))?;
    let row = root(thumb) - root(far);
    rest.sort_by(|a, b| root(*b).dot(row).total_cmp(&root(*a).dot(row)));
    let mut out = vec![arm.wrist];
    for (n, i) in std::iter::once(thumb).chain(rest).enumerate() {
        let (l, k, len) = &lines[i];
        let (tip, web) = (tips[i], l.at[*k]);
        // the knuckle lies in the palm, behind the place where the fingers part
        let into = (web - l.at[k / 2]).normalize_or(-along);
        let knuckle = web + into * len * if n == 0 { 0.5 } else { 0.35 };
        let whole = len + knuckle.distance(web);
        let on = |share: f32| { let want = share * whole - knuckle.distance(web); if want <= 0.0 { knuckle.lerp(web, share * whole / knuckle.distance(web).max(1e-9)) } else { l.point(k + 1, 1.0 - want / len) } };
        out.extend([knuckle, on(0.45), on(0.74), tip]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use genga_geo::{join, remesh};

    /// A doll of balls and rods whose joints are known. `down`: how far the arms hang, in degrees.
    fn doll(down: f32, turn: f32, hat: bool) -> (Body, Vec<(usize, Vec3)>) {
        let ball = Primitive::from_name("sphere").unwrap().build();
        let mut parts = vec![];
        let mut rod = |a: Vec3, b: Vec3, r: f32| {
            let n = 8;
            for i in 0..=n {
                parts.push((ball.clone(), Affine3A::from_scale_rotation_translation(Vec3::splat(r), Quat::IDENTITY, a.lerp(b, i as f32 / n as f32))));
            }
        };
        let mut known = vec![];
        for (s, x) in [(0, 1.0), (1, -1.0)] {
            let (hip, knee, ankle) = (vec3(0.1 * x, 0.0, 0.92), vec3(0.11 * x, 0.0, 0.5), vec3(0.12 * x, 0.02, 0.09));
            rod(hip, knee, 0.075);
            rod(knee, ankle, 0.055);
            rod(ankle.with_z(0.04), ankle + vec3(0.0, -0.16, -0.05), 0.04);
            let to = Quat::from_rotation_y(down.to_radians() * x) * Vec3::X * x;
            let shoulder = vec3(0.18 * x, 0.0, 1.42);
            rod(shoulder, shoulder + to * 0.52, 0.045);
            rod(shoulder + to * 0.52, shoulder + to * 0.68, 0.035);
            rod(shoulder, vec3(0.05 * x, 0.0, 1.42), 0.05);
            known.extend([(at::HIP[s], hip), (at::KNEE[s], knee), (at::ANKLE[s], ankle), (at::SHOULDER[s], shoulder), (at::ELBOW[s], shoulder + to * 0.29)]);
        }
        rod(vec3(0.05, 0.0, 0.98), vec3(0.06, 0.0, 1.38), 0.12);
        rod(vec3(-0.05, 0.0, 0.98), vec3(-0.06, 0.0, 1.38), 0.12);
        rod(Vec3::Z * 1.4, Vec3::Z * 1.6, 0.05);
        rod(Vec3::Z * 1.65, Vec3::Z * 1.7, 0.1);
        if hat {
            // a wide brim, and whiskers that hang from it towards the face
            for x in [1.0, -1.0] { rod(vec3(0.08 * x, -0.03, 1.62), vec3(0.42 * x, -0.03, 1.76), 0.02); }
            parts.push((ball.clone(), Affine3A::from_scale_rotation_translation(vec3(0.5, 0.5, 0.04), Quat::IDENTITY, Vec3::Z * 1.78)));
        }
        let joined = join::join(&parts.iter().map(|(m, t)| join::Part { mesh: m, transform: *t, materials: None }).collect::<Vec<_>>());
        let m = remesh::voxel(&joined, 0.02, true).unwrap();
        let q = Quat::from_rotation_z(turn);
        let at: Vec<Vec3> = m.positions.iter().map(|p| q * *p).collect();
        let tris = m.triangulate().0.iter().map(|t| t.map(|c| m.corner_verts[c as usize])).collect::<Vec<_>>();
        let normal = m.vert_normals().iter().map(|n| q * *n).collect();
        let b = Body { bounds: Aabb::from_points(&at), parts: vec![Part { object: "doll".into(), normal, uv: vec![], color: vec![], slot: vec![0; tris.len()], paint: vec![Default::default()], at, tris }] };
        (b, known.into_iter().map(|(i, p)| (i, q * p)).collect())
    }
    #[test]
    fn joints_of_a_doll_are_found_whatever_way_it_stands() {
        for (down, turn, hat) in [(0.0, 0.0, false), (50.0, 0.0, false), (65.0, 0.0, false), (45.0, 1.5708, false), (45.0, 3.1416, false), (55.0, 0.0, true)] {
            let (b, known) = doll(down, turn, hat);
            let j = shape(&b).unwrap_or_else(|e| panic!("arms {down} turned {turn} hat {hat}: {e}"));
            for (i, p) in known {
                let q = j.get(i).unwrap();
                assert!(q.distance(p) < 0.055, "arms {down} turned {turn} hat {hat}, point {i}: {q} instead of {p}");
            }
            assert!(j.get(at::BIG_TOE[0]).unwrap().dot(j.front) > 0.1);
        }
    }
    #[test]
    fn arms_on_the_body_are_found_or_refused_but_never_wrong() {
        for hat in [false, true] {
            let (b, known) = doll(88.0, 0.0, hat);
            match shape(&b) {
                Err(e) => assert!(e.to_string().contains("arm"), "{e}"),
                Ok(j) => for (i, p) in known { let q = j.get(i).unwrap(); assert!(q.distance(p) < 0.08, "hat {hat}, point {i}: {q} instead of {p}"); },
            }
        }
    }
}
