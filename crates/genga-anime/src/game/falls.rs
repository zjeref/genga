//! Falling down and lying there: the feet stand as long as they carry something, the hips come down as fast as things
//! fall, and in the end the whole body rests on the ground, whatever its proportions.

use super::people::Person;
use super::*;
use crate::motion::*;

/// Through these points without overshooting; it stands still at both ends.
fn flow(p: &[(f32, f32)], t: f32) -> f32 {
    let i = p.partition_point(|k| k.0 <= t);
    if i == 0 { return p[0].1 }
    if i == p.len() { return p[i - 1].1 }
    let rise = |i: usize| (p[i + 1].1 - p[i].1) / (p[i + 1].0 - p[i].0).max(1e-4);
    let slope = |i: usize| if i == 0 || i + 1 == p.len() { 0.0 } else { let (a, b) = (rise(i - 1), rise(i)); if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) } };
    let long = p[i].0 - p[i - 1].0;
    let u = (t - p[i - 1].0) / long.max(1e-4);
    let (a, b, c, d) = (p[i - 1].1, slope(i - 1) * long, p[i].1, slope(i) * long);
    let (u2, u3) = (u * u, u * u * u);
    a * (2.0 * u3 - 3.0 * u2 + 1.0) + b * (u3 - 2.0 * u2 + u) + c * (3.0 * u2 - 2.0 * u3) + d * (u3 - u2)
}
fn share(from: f32, to: f32, t: f32) -> f32 { ((t - from) / (to - from).max(1e-4)).clamp(0.0, 1.0) }

/// How far seat and belly give way under the weight of the body, share of the height.
const SOFT: f32 = 0.006;

/// Where a foot is, and where its knee points.
#[derive(Clone, Copy)]
struct Step {
    foot: Foot,
    knee: Vec3,
}

/// When what happens, seconds: the blow, seat or knees on the ground, the trunk on the ground.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fall {
    pub back: bool,
    pub hurt: f32,
    pub down: f32,
    pub hit: f32,
}

impl Person {
    /// A foot that stands on its ball with the heel up; `ball` on the ground.
    fn on_ball(&self, side: usize, ball: Vec3, yaw: f32, pitch: f32) -> Foot {
        let turn = Quat::from_rotation_z(yaw) * Quat::from_rotation_x(pitch);
        let point = if pitch >= 0.0 { self.f.sole[side].roll } else { self.f.sole[side].heel };
        Foot { ankle: ball + Quat::from_rotation_z(yaw) * (point - self.f.sole[side].ball) - turn * point, turn, toes: pitch.clamp(0.0, 1.1) }
    }
    /// Places the character so that the middle between its hip joints is there.
    fn hang(&self, s: &mut Stance, mid: Vec3) {
        let j = self.f.joints(s);
        let b = &self.f.bones;
        s.hips += mid - (j[b.leg[LEFT][0]].at + j[b.leg[RIGHT][0]].at) / 2.0;
    }
    /// The lowest of these points.
    pub(super) fn low_of(&self, s: &Stance, points: &[(usize, Vec3)]) -> f32 {
        let j = self.tree.joints(&self.frame(s, s));
        points.iter().map(|(b, p)| self.tree.carry(&j, *b, *p).z).fold(f32::MAX, f32::min)
    }
    /// The skin of pelvis, chest and head, and of the thighs as they are when they lie in line with the pelvis: what a body
    /// lies on. A sheath or a tail that sticks out of the pelvis carries nobody.
    fn trunk(&self) -> [Vec<(usize, Vec3)>; 4] {
        let (t, b) = (&self.tree, &self.f.bones);
        let of = |bones: Vec<usize>| -> Vec<(usize, Vec3)> { bones.into_iter().flat_map(|b| t.hull[b].iter().map(move |p| (b, *p))).collect() };
        let low = if b.spine.len() > 2 { 1 } else { 0 };
        let mut pelvis = of([b.hips].into_iter().chain(b.spine[..low].iter().copied()).collect());
        let mut thighs = vec![];
        for [hip, shin, _] in b.leg {
            let z = t.rest[shin].at.z;
            thighs.extend(t.hull[hip].iter().filter(|p| p.z > z).map(|p| (b.hips, *p)));
        }
        if let Some((mid, half)) = t.bulk[b.hips] {
            for (_, p) in pelvis.iter_mut().chain(&mut thighs) { if (p.y - mid.y).abs() > 1.6 * half.y { p.y = p.y.clamp(mid.y - 1.15 * half.y, mid.y + 1.15 * half.y) } }
        }
        let chest = of(b.spine[low..].iter().copied().chain(b.shoulder.into_iter().flatten()).collect());
        // long hair lies on the ground beside it; a helmet reaches down to the neck
        let mut head = b.head.first().map_or(vec![], |h| of(t.below(*h)));
        if let Some(h) = b.head.first() { let z = t.rest[*h].at.z; head.retain(|(_, p)| p.z > z) }
        [pelvis, chest, head, thighs]
    }
    /// The trunk on the ground: pelvis, chest and head all touch it. The seat does in any case: with a big head or a wide hat
    /// it leans against that, half sitting.
    fn settle(&self, s: &Stance, back: bool) -> (Stance, bool) {
        let (f, size) = (&self.f, self.tree.size);
        let [pelvis, chest, head, thighs] = self.trunk();
        let trunk = [pelvis, chest, head];
        let (hips, spine, head) = if back { ([-88.0, 3.0, 4.0], [4.0, 0.0, 3.0], [6.0, 4.0, 18.0]) } else { ([88.0, -3.0, 0.0], [0.0, 0.0, 3.0], [-4.0, 0.0, 44.0]) };
        let make = |p: [f32; 3]| {
            let mut x = s.clone();
            f.set(&mut x, f.bones.hips, [hips[0] + p[0], hips[1], hips[2]]);
            f.spine(&mut x, [spine[0] + p[1], spine[1], spine[2]]);
            f.head(&mut x, [head[0] + p[2], head[1], head[2]]);
            x
        };
        // the legs lie flat, however the hips are tilted
        let legs = self.low_of(&make([0.0; 3]), &thighs);
        let cost = |p: [f32; 3]| {
            let x = make(p);
            let mut low = trunk.each_ref().map(|g| if g.is_empty() { f32::MAX } else { self.low_of(&x, g) });
            low[0] = low[0].min(legs);
            // the seat gives way a little; chest and head are not in the ground
            let seat = low[0] + SOFT * size;
            let floor = seat.min(low[1].min(low[2]) + 0.004 * size);
            let off = |i: usize| if low[i] == f32::MAX { 0.0 } else { (low[i] - seat) / size };
            let gap: f32 = [1, 2].map(|i| { let d = off(i); d * d * if d < 0.0 { 60.0 } else { [0.0, 1.0, 0.4][i] } }).iter().sum();
            (gap + 2e-4 * p.iter().zip([1.0, 1.0, 0.6]).map(|(x, w)| (x / 45.0).powi(2) * w).sum::<f32>(), floor)
        };
        // flat, or with the back or the belly bent the one way or the other
        let mut best = [[0.0f32; 3], [0.0, 14.0, -28.0], [0.0, -10.0, 24.0]].map(|p| (p, cost(p).0));
        for best in &mut best {
            for step in [14.0, 7.0, 3.5, 1.5, 0.7] {
                for _ in 0..12 {
                    let was = best.1;
                    for i in 0..3 {
                        for d in [step, -step] {
                            let mut p = best.0;
                            p[i] += d;
                            if p[1].abs() > 48.0 || p[2].abs() > 52.0 { continue }
                            let c = cost(p).0;
                            if c < best.1 { *best = (p, c) }
                        }
                    }
                    if best.1 >= was { break }
                }
            }
        }
        let best = best.into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        let mut x = make(best.0);
        x.hips.z -= cost(best.0).1;
        // a flap that hangs from the belt lies between it and the ground; a sheath or a tail does not carry it
        let flap: Vec<(usize, Vec3)> = self.body.iter().flat_map(|b| b.seat.iter().map(|p| (f.bones.hips, *p))).collect();
        let deep = if flap.is_empty() { 0.0 } else { -self.low_of(&x, &flap) / size };
        if (0.012..0.045).contains(&deep) { x.hips.z += (deep - 0.012) * size }
        let chest = if trunk[1].is_empty() { 0.0 } else { self.low_of(&x, &trunk[1]) / size };
        if !back || chest < 0.08 { return (x, false) }
        // a hat or a head that keeps the back so far up: it stays on its seat, sinks forward and the head hangs
        let mut x = s.clone();
        f.set(&mut x, f.bones.hips, [-8.0, 4.0, 5.0]);
        f.spine(&mut x, [30.0, 7.0, 4.0]);
        f.head(&mut x, [30.0, 8.0, 10.0]);
        x.hips.z -= self.low_of(&x, &trunk[0]) + SOFT * size;
        (x, true)
    }
    /// A leg that lies: heel or instep on the ground, nothing of it in the ground. `reach`: how far it is stretched, `out`: to the side.
    fn lay_leg(&self, s: &mut Stance, side: usize, back: bool, reach: f32, out: f32) -> Step {
        let (f, t) = (&self.f, &self.tree);
        let (k, [hip, shin, foot]) = (sign(side), f.bones.leg[side]);
        let leg = f.size.leg;
        let feet: Vec<usize> = t.below(foot);
        // on the back the toes point up and fall outwards, on the belly they point back
        let turn = if back { Quat::from_rotation_y(k * (24.0 + 60.0 * out).to_radians()) * Quat::from_rotation_x(-62f32.to_radians()) } else { Quat::from_rotation_z(k * 0.25) * Quat::from_rotation_x(150f32.to_radians()) };
        let mut best: Option<(f32, Stance, Step)> = None;
        // on the belly with something thick in front of the knee: the knee goes out to the side
        let knees = if back { vec![vec3(k * (0.12 + 1.2 * out), -0.1, 1.0)] } else { vec![vec3(k * 0.3, 0.0, -1.0), vec3(k, 0.0, -0.15)] };
        'free: for (knee, less) in knees.into_iter().flat_map(|n| [0.0, 0.04, 0.08, 0.13, 0.19, 0.26].map(|l| (n.normalize(), l))) {
            let mut x = s.clone();
            let mut j = f.joints(&x);
            let from = j[hip].at;
            let along = vec3(k * out, if back { -1.0 } else { 1.0 }, 0.0).normalize();
            let mut step = Step { foot: Foot { ankle: (from + along * (reach - less) * leg).with_z(0.08 * leg), turn, toes: 0.0 }, knee };
            for _ in 0..4 {
                f.leg(&mut x, &mut j, side, &step.foot, step.knee);
                let tj = t.joints(&self.frame(&x, &x));
                step.foot.ankle.z -= t.lowest(&tj, |b| feet.contains(&b));
            }
            f.leg(&mut x, &mut j, side, &step.foot, step.knee);
            let low = t.lowest(&t.joints(&self.frame(&x, &x)), |b| b == hip || b == shin);
            if best.as_ref().is_none_or(|b| low > b.0 + 0.002 * t.size) { best = Some((low, x, step)) }
            if low > -0.004 * t.size { break 'free }
        }
        let (_, x, step) = best.unwrap();
        *s = x;
        step
    }

    /// Hips, trunk and legs of a fall; the arms do what the keys said.
    pub(super) fn fall(&self, run: &mut [Stance], how: Fall) {
        let f = &self.f;
        let b = &f.bones;
        let leg = f.size.leg;
        let Fall { back, hurt, down, hit } = how;
        let first = run[0].clone();
        let j0 = f.joints(&first);
        let mid = |j: &[Joint]| (j[b.leg[LEFT][0]].at + j[b.leg[RIGHT][0]].at) / 2.0;
        let start = mid(&j0);
        let own = self.stand.hips.unwrap_or_default();
        // where each foot stands, and where one step brings it
        let feet = [LEFT, RIGHT].map(|s| {
            let foot = f.foot_of(&j0, s);
            let d = foot.turn * Vec3::NEG_Y;
            ((foot.ankle + foot.turn * f.sole[s].ball).with_z(0.0), d.x.atan2(-d.y))
        });
        let mut to = feet;
        let who = if back { RIGHT } else if feet[LEFT].0.y > feet[RIGHT].0.y { LEFT } else { RIGHT };
        if back { to[who].0.y = feet[LEFT].0.y.max(feet[RIGHT].0.y) + 0.2 * leg } else { to[who].0.y = feet[1 - who].0.y }
        let steps = to[who].0.distance(feet[who].0) > 0.04 * leg;
        if !steps { to = feet }
        // it gives way when the step is made
        let weak = hurt + 0.45 * (down - hurt);
        let stand = |side: usize, t: f32, pitch: f32| -> Foot {
            let ((a, yaw), (c, _)) = (feet[side], to[side]);
            if a == c || t <= 0.4 * hurt { return self.on_ball(side, a, yaw, pitch) }
            let u = share(0.4 * hurt, weak, t);
            let w = smoothstep(0.12, 0.88, u);
            let up = (std::f32::consts::PI * u).sin().max(0.0).powf(0.6);
            let mut foot = self.on_ball(side, a.lerp(c, w), yaw, pitch.max(0.35 * (std::f32::consts::PI * u).sin()));
            foot.ankle.z += 0.09 * leg * up;
            foot
        };
        let (mut lie, sits) = self.settle(run.last().unwrap(), back);
        let slerp = |a: &Stance, b: &Stance, bones: &[usize], w: f32, out: &mut Stance| for x in bones { out.turn[*x] = a.turn[*x].slerp(b.turn[*x], w) };
        let trunk = self.trunk()[..3].concat();
        let rests = |s: &mut Stance| { let low = self.low_of(s, &trunk) + SOFT * self.tree.size; if low < 0.0 { s.hips.z -= low } };
        let [thigh, shin] = { let [u, l, a] = b.leg[LEFT]; [f.rest[u].at.distance(f.rest[l].at), f.rest[l].at.distance(f.rest[a].at)] };
        let bounce = |t: f32| { let u = share(hit, hit + 0.55 * (hit - down).max(0.15), t); (std::f32::consts::PI * u).sin() * (1.0 - u) };

        // the lying hips against the place where they come down
        let high = mid(&f.joints(&lie)).z;
        if back {
            let y = (to[LEFT].0.y + to[RIGHT].0.y) / 2.0 + 0.2 * leg + 0.56 * leg;
            self.hang(&mut lie, vec3(start.x, y, high));
            let ends = [self.lay_leg(&mut lie, LEFT, true, 0.97, 0.05), self.lay_leg(&mut lie, RIGHT, true, 0.91, 0.12)];
            let fly = (down + 0.35 * (hit - down), hit + 0.45 * (hit - down));
            for (i, s) in run.iter_mut().enumerate() {
                let t = i as f32 / self.fps;
                let u = share(weak, down, t);
                let v = share(down, hit, t);
                let before = [(0.0, own[0]), (hurt, own[0] - 15.0), (weak, own[0] + 2.0), (down, -26.0)];
                let bend = if t < down { flow(&before, t) } else { -26.0 + (if sits { -8.0 } else { -88.0 } + 26.0) * v.powf(1.6) };
                f.set(s, b.hips, [bend, own[1] + 5.0 * (std::f32::consts::PI * share(0.0, down, t)).sin(), flow(&[(0.0, own[2]), (hurt, own[2] + 14.0), (down, own[2] + 5.0), (hit, 4.0)], t)]);
                if t > down { s.turn[b.hips] = s.turn[b.hips].slerp(lie.turn[b.hips], v * v) }
                let was = s.clone();
                slerp(&was, &lie, &b.spine, smoothstep(0.1, 1.0, v), s);
                slerp(&was, &lie, &b.head, smoothstep(0.25, 1.0, share(down, hit + 0.12 * (hit - down), t)), s);
                if t > hit { let k = 5.0 * bounce(t); let c = *b.spine.last().unwrap_or(&b.hips); s.turn[c] = (s.turn[c] * f.body.turn(c, [k, 0.0, 0.0])).normalize() }
                let drop = flow(&[(0.0, start.z), (hurt, start.z - 0.03 * leg), (weak, start.z - 0.16 * leg)], t);
                let y = flow(&[(0.0, start.y), (hurt, start.y + 0.07 * leg), (weak, start.y + 0.24 * leg), (down, y)], t);
                self.hang(s, vec3(start.x, y, drop + (high - drop) * u * u));
                rests(s);
                let mut j = f.joints(s);
                for side in [LEFT, RIGHT] {
                    let w = share(fly.0, fly.1, t);
                    let here = Step { foot: stand(side, t.min(fly.0), 0.5 * smoothstep(0.7, 1.0, u) * if side == LEFT { 0.0 } else { 1.0 }), knee: Quat::from_rotation_z(0.8 * feet[side].1) * vec3(0.0, u - 1.0, u + 1e-3) };
                    let end = &ends[side];
                    let mut foot = Foot { ankle: here.foot.ankle.lerp(end.foot.ankle, smoothstep(0.0, 1.15, w) / smoothstep(0.0, 1.15, 1.0)), turn: here.foot.turn.slerp(end.foot.turn, smoothstep(0.0, 0.9, w)), toes: here.foot.toes * (1.0 - w) };
                    foot.ankle.z += [0.95, 0.75][side] * leg * w * (1.0 - w);
                    f.leg(s, &mut j, side, &foot, here.knee.lerp(end.knee, w).normalize_or(Vec3::NEG_Y));
                }
            }
            return;
        }

        // forwards: on the knees first, then over them like a plank
        let round = {
            let [u, l, _] = b.leg[LEFT];
            let k = f.rest[l].at;
            [u, l].iter().flat_map(|x| &self.tree.hull[*x]).filter(|p| (p.z - k.z).abs() < 0.12 * leg).map(|p| k.y - p.y).fold(0.03 * leg, f32::max)
        };
        // as far on the toes as a thick foot allows
        let into = |a: f32| [LEFT, RIGHT].iter().flat_map(|s| {
            let foot = b.leg[*s][2];
            let round = f.rest[foot].at + f.sole[*s].roll;
            self.tree.hull[foot].iter().map(move |p| (round + Quat::from_rotation_x(a) * (*p - round)).z)
        }).fold(0.0, f32::min);
        let tip = [56f32, 50.0, 44.0, 38.0, 32.0].map(f32::to_radians).into_iter().find(|a| into(*a) > -0.01 * self.tree.size).unwrap_or(0.45);
        let ankles = [LEFT, RIGHT].map(|s| stand(s, down, tip).ankle);
        let ankle = (ankles[0] + ankles[1]) / 2.0;
        let knee = vec3(start.x, ankle.y - (shin * shin - (ankle.z - round).powi(2)).max(0.0).sqrt(), round);
        let lean = |a: f32| knee + vec3(0.0, -a.sin(), a.cos()) * thigh;
        let flat = ((high - round) / thigh).clamp(-0.2, 0.9).acos();
        self.hang(&mut lie, lean(flat).with_z(high));
        let over = down + 0.22 * (hit - down);
        let kneel = lean(-0.1);
        let toes = [LEFT, RIGHT].map(|s| self.tree.below(b.leg[s][2]));
        let ends = [LEFT, RIGHT].map(|s| {
            let mut x = lie.clone();
            let h = f.joints(&x)[b.leg[s][0]].at;
            self.lay_leg(&mut x, s, false, (knee.y + (shin * shin - round * round * 0.2).sqrt() - h.y) / leg, 0.05)
        });
        for (i, s) in run.iter_mut().enumerate() {
            let t = i as f32 / self.fps;
            let u = share(weak, down, t);
            let v = share(over, hit, t);
            let bend = if t < over { flow(&[(0.0, own[0]), (hurt, own[0] + 16.0), (weak, own[0] + 14.0), (down, 4.0), (over, 12.0)], t) } else { 12.0 + 76.0 * v.powf(1.9) };
            f.set(s, b.hips, [bend, own[1] - 4.0 * (std::f32::consts::PI * share(0.0, over, t)).sin(), own[2] * (1.0 - share(0.0, down, t)) + 6.0 * (std::f32::consts::PI * share(0.0, hit, t)).sin()]);
            if t > over { s.turn[b.hips] = s.turn[b.hips].slerp(lie.turn[b.hips], v * v) }
            let was = s.clone();
            slerp(&was, &lie, &b.spine, smoothstep(0.3, 1.0, v), s);
            slerp(&was, &lie, &b.head, smoothstep(0.4, 1.0, share(over, hit + 0.1 * (hit - over), t)), s);
            if t > hit { let k = -4.0 * bounce(t); let c = *b.spine.last().unwrap_or(&b.hips); s.turn[c] = (s.turn[c] * f.body.turn(c, [k, 0.0, 0.0])).normalize() }
            let at = if t < down {
                let z = flow(&[(0.0, start.z), (hurt, start.z - 0.05 * leg), (weak, start.z - 0.14 * leg)], t);
                vec3(start.x, flow(&[(0.0, start.y), (hurt, start.y + 0.05 * leg), (weak, start.y + 0.35 * (kneel.y - start.y)), (down, kneel.y)], t), z + (kneel.z - z) * u * u)
            } else {
                lean(-0.1 + (flat + 0.1) * v.powf(2.1))
            };
            self.hang(s, at);
            rests(s);
            let mut j = f.joints(s);
            // the feet leave the ground when it topples, and kick up when the trunk lands
            let kick = if t > over { (std::f32::consts::PI * share(over, hit + 0.55 * (hit - over), t).powf(0.8)).sin().max(0.0) } else { 0.0 };
            let w = smoothstep(0.0, 1.0, share(over + 0.12 * (hit - over), hit + 0.3 * (hit - over), t));
            for side in [LEFT, RIGHT] {
                let here = stand(side, t.min(down), tip * smoothstep(hurt, down, t));
                let end = &ends[side];
                let mut foot = Foot { ankle: here.ankle.lerp(end.foot.ankle, w), turn: here.turn.slerp(end.foot.turn, w), toes: here.toes * (1.0 - w) };
                let a = [0.5, 0.38][side] * kick;
                let from = foot.ankle - knee.with_x(foot.ankle.x);
                foot.ankle = knee.with_x(foot.ankle.x) + Quat::from_rotation_x(a) * from;
                foot.turn = Quat::from_rotation_x(a) * foot.turn;
                let pole = vec3(0.0, -1.0, -0.15).lerp(end.knee, smoothstep(0.0, 1.0, v)).normalize_or(Vec3::NEG_Y);
                f.leg(s, &mut j, side, &foot, pole);
                // long toes turn over well above the ground
                if kick > 0.0 {
                    for _ in 0..2 {
                        let low = self.tree.lowest(&self.tree.joints(&self.frame(s, s)), |b| toes[side].contains(&b));
                        foot.ankle.z += (0.03 * self.tree.size * (20.0 * kick).min(1.0) - low).max(0.0);
                        f.leg(s, &mut j, side, &foot, pole);
                    }
                }
            }
        }
    }
}
