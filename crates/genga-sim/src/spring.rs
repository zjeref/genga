//! Spring bones: hair, ribbons, skirts and tails that swing after the body.
//!
//! The settings mean what they mean in VRM 1.0: at 60 steps per second the tip of a bone keeps
//! `1 - drag` of its motion and moves by `stiffness / 60` metres towards its pose and `gravity / 60`
//! metres down. Here the same forces act in smaller steps, so the swing looks the same at any frame
//! rate and short stiff bones stay calm.
//!
//! `drag` is the air: what it keeps from going along with the bones. So a wind pulls by the same number, and a
//! chain that feels less of the air (`air` below 1) is carried along by a character that runs.
//!
//! A skirt (`hang`) does not turn with the thighs like a stiff bell: it hangs from the hips, legs push it aside, and
//! only thighs that are lifted, as on a chair, take it along. A chain with a `limit` stays in its own upright plane, away
//! from the middle, and opens no further than that from its place on its parent.

use crate::{fields::Fields, timeline::*, *};

const RATE: f32 = 240.0;
// a skirt on moving legs, in radians: how far it may swing out past what the legs need, how far it may hang behind that,
// how far to the side (in lengths of the bone), and how much later than its neighbours it follows a leg
const RISE: f32 = 0.2;
const SINK: f32 = 0.9;
const SIDE: f32 = 0.2;
const SLACK: f32 = 0.1;
// cloth in front of a thigh opens as far as the thigh and a bit more; beside it by this power of the cosine
const MARGIN: f32 = 0.2;
const NARROW: f32 = 1.6;
// the further bones of a chain with a limit open so far from the one above, radians; those of a tight one hardly do
const AFTER: f32 = 0.35;
/// Room between skin and cloth, metres.
const CLOTH: f32 = 0.006;
// wind as it is drawn: hair and folds feel this share of it, and its waves run along them no faster than this (m/s), so that
// one drawing follows from the other
const FELT: f32 = 0.55;
const WAVES: f32 = 0.9;

#[derive(Default)]
pub struct SpringCache {
    key: Option<(u64, SimTime)>,
    joints: Vec<Joint>,
    legs: Option<Legs>,
    /// how far the pose turned in the last step, radians
    turned: f32,
    frames: Timeline<Vec<Tip>>,
    /// joints' and colliders' bones at a frame, in the world
    now: Option<(i32, Pose)>,
    out: Option<(f32, Arc<Vec<(usize, Affine3A)>>)>,
    warnings: Warnings,
}
/// End of a sprung bone in the world.
#[derive(Clone, Copy, Debug)]
struct Tip {
    x: Vec3,
    v: Vec3,
}
struct Joint {
    bone: usize,
    /// end of the bone in its own space
    tail: Vec3,
    /// nearest sprung bone above it
    above: Option<usize>,
    /// first sprung bone of its chain
    top: usize,
    stiffness: f32,
    drag: f32,
    pull: Vec3,
    air: f32,
    radius: f32,
    /// length of its chain, to recognise jumps
    chain: f32,
    colliders: Vec<Ball>,
    hang: Option<Hang>,
    /// away from the body in the bone's own space, and the largest angle that way
    limit: Option<(Vec3, f32)>,
}
/// One bone of a skirt, all at rest.
struct Hang {
    rest: Affine3A,
    /// from the first bone of its chain
    from_top: Vec3,
    /// 1 = on the left .. 0 = on the right
    left: f32,
    /// middle of the skirt, and the way from there through this chain
    centre: Vec3,
    out: Vec3,
    /// half of the way to the next chain, as a share of the distance from the middle
    wide: f32,
    /// number of the bone in its chain, and the same bones of the chains beside it
    level: usize,
    beside: [usize; 2],
}
/// Where a skirt bone may go now: away from the middle, by this share like cloth over legs.
#[derive(Clone, Copy)]
struct Drape {
    centre: Vec3,
    out: Vec3,
    share: f32,
}
/// What a skirt hangs from and lies on: bones and how they are at rest.
struct Legs {
    hips: (usize, Affine3A),
    /// left, right: the bone, its turn at rest, its direction at rest
    thigh: [(usize, Quat, Vec3); 2],
}
/// Sphere, or capsule when the two ends differ.
#[derive(Clone)]
struct Ball {
    bone: usize,
    follows: Option<usize>,
    a: Vec3,
    b: Vec3,
    radius: f32,
    leg: bool,
}
#[derive(Clone)]
struct Pose {
    /// where the whole character is
    at: Vec3,
    /// what the wind does at the end of every joint
    wind: Vec<Vec3>,
    joints: Vec<Trs>,
    drapes: Vec<Option<Drape>>,
    /// per joint, per collider
    balls: Vec<Vec<Trs>>,
}
#[derive(Clone, Copy)]
struct Trs {
    t: Vec3,
    q: Quat,
    s: Vec3,
}
impl Trs {
    fn of(m: Affine3A) -> Trs {
        let (s, q, t) = m.to_scale_rotation_translation();
        if t.is_finite() && q.is_finite() && s.is_finite() { Trs { t, q: q.normalize(), s } } else { Trs { t: Vec3::ZERO, q: Quat::IDENTITY, s: Vec3::ONE } }
    }
    fn lerp(&self, o: &Trs, t: f32) -> Affine3A {
        let near = if self.q.dot(o.q) < 0.0 { -o.q } else { o.q };
        Affine3A::from_scale_rotation_translation(self.s.lerp(o.s, t), Quat::from_vec4(Vec4::from(self.q).lerp(Vec4::from(near), t)).normalize(), self.t.lerp(o.t, t))
    }
}

impl SpringCache {
    /// (bone index, new bone space -> armature space) for every bone in a spring chain at `frame`.
    /// Bones hanging below a chain keep their pose relative to their parent (the caller does that).
    pub fn bones(&mut self, key: u64, t: SimTime, a: &Armature, frame: f32, input: &mut dyn FnMut(f32) -> SpringInput) -> Arc<Vec<(usize, Affine3A)>> {
        if self.key != Some((key, t)) {
            *self = SpringCache { key: Some((key, t)), ..Default::default() };
            self.joints = joints(a, &mut self.warnings);
            self.legs = legs(a);
        }
        if let Some((_, o)) = self.out.as_ref().filter(|o| o.0 == frame) {
            return o.clone();
        }
        let (k, u) = split(frame, t.frame_start);
        if self.joints.is_empty() || !frame.is_finite() || !(t.fps > 0.0) {
            return Default::default();
        }
        let now = input(frame);
        let back = now.object_to_world.inverse();
        if now.pose.len() != a.bones.len() || !back.is_finite() {
            return Default::default();
        }
        let bones = pose(&self.joints, self.legs.as_ref(), &now, frame / t.fps);
        let tips: Vec<Vec3> = if k < 0 {
            // before the start: settled in the pose of that moment
            settle(&self.joints, &bones, Vec3::ZERO).iter().map(|t| t.x).collect()
        } else {
            let a = self.frame(k, t, input);
            if u > 0.0 {
                let b = self.frame(k + 1, t, input);
                a.iter().zip(&*b).map(|(a, b)| a.x.lerp(b.x, u)).collect()
            } else {
                a.iter().map(|a| a.x).collect()
            }
        };
        let m = aim(&self.joints, &bones, &bones, 1.0, &tips);
        let out: Vec<_> = self.joints.iter().zip(m).map(|(j, m)| (j.bone, back * m)).filter(|m| m.1.is_finite()).collect();
        let out = Arc::new(out);
        self.out = Some((frame, out.clone()));
        out
    }
    /// Last whole frame computed so far.
    pub fn computed(&self) -> Option<f32> {
        Some(self.frames.reached()? as f32 + self.key?.1.frame_start)
    }
    /// What went wrong or deserves attention, each thing once.
    pub fn warnings(&self) -> &[String] {
        self.warnings.list()
    }

    fn frame(&mut self, k: i32, t: SimTime, input: &mut dyn FnMut(f32) -> SpringInput) -> Arc<Vec<Tip>> {
        if let Some(f) = self.frames.get(k) {
            return f;
        }
        let at = |k: i32| t.frame_start + k as f32;
        let bytes = self.joints.len() * std::mem::size_of::<Tip>();
        if self.frames.reached().is_none() {
            let p = pose(&self.joints, self.legs.as_ref(), &input(at(0)), at(0) / t.fps);
            self.frames.put(0, settle(&self.joints, &p, Vec3::ZERO), bytes);
            self.now = Some((0, p));
        }
        let (mut j, mut tips) = self.frames.before(k).expect("frame 0 is always there");
        while j < k {
            let from = match self.now.take().filter(|n| n.0 == j) {
                Some(n) => n.1,
                None => pose(&self.joints, self.legs.as_ref(), &input(at(j)), at(j) / t.fps),
            };
            j += 1;
            let to = pose(&self.joints, self.legs.as_ref(), &input(at(j)), at(j) / t.fps);
            // a pose that is there from one picture to the next has no movement: everything hangs as it would by then
            let turn = turned_by(&from, &to);
            let new = if turn > 0.2 && turn > 3.0 * self.turned {
                let after = pose(&self.joints, self.legs.as_ref(), &input(at(j + 1)), at(j + 1) / t.fps);
                (turn > 3.0 * turned_by(&to, &after)).then(|| (after.at - to.at) * t.fps)
            } else { None };
            self.turned = turn;
            let mut next = match new { Some(way) => settle(&self.joints, &to, way), None => step(&self.joints, &from, &to, &tips, t.fps) };
            if next.iter().any(|t| !t.x.is_finite() || !t.v.is_finite()) {
                self.warnings.add("a spring bone went wrong and was put back into its pose");
                next = settle(&self.joints, &to, Vec3::ZERO);
                next.iter_mut().filter(|t| !t.x.is_finite()).for_each(|t| *t = Tip { x: Vec3::ZERO, v: Vec3::ZERO });
            }
            self.now = Some((j, to));
            self.frames.put(j, next, bytes);
            tips = self.frames.get(j).unwrap();
        }
        tips
    }
}

fn joints(a: &Armature, warn: &mut Warnings) -> Vec<Joint> {
    fn depth<'a>(a: &'a Armature, mut b: &'a Bone) -> usize {
        let mut n = 0;
        while let Some(p) = b.parent.as_ref().and_then(|p| a.bones.get(p)).filter(|_| n < 1000) {
            (b, n) = (p, n + 1);
        }
        n
    }
    let role = |r: &str| a.humanoid.get(r).and_then(|b| a.bones.get_index_of(b));
    let hips = role("hips");
    let limbs = ["leftUpperLeg", "rightUpperLeg", "leftLowerLeg", "rightLowerLeg"].map(role);
    // the chains of the skirts, around their middle
    let tops: Vec<Vec3> = a.springs.iter().filter(|c| c.hang).filter_map(|c| c.bones.first().and_then(|b| a.bones.get(b)).map(|b| b.head)).collect();
    let centre = tops.iter().sum::<Vec3>() / tops.len().max(1) as f32;
    let held: Vec<Vec3> = a.springs.iter().filter(|c| c.limit > 0.0).filter_map(|c| a.bones.get(c.bones.first()?)).map(|b| b.head).collect();
    let body = held.iter().sum::<Vec3>() / held.len().max(1) as f32;
    let around = |v: Vec3| (v.y - centre.y).atan2(v.x - centre.x);
    let wide = role("leftUpperLeg").zip(hips).map_or(0.1, |(l, h)| (a.bones[l].head.x - a.bones[h].head.x).abs()).max(1e-3);
    let mut list: Vec<(usize, Joint)> = vec![];
    for c in &a.springs {
        let found: Vec<usize> = c.bones.iter().filter_map(|b| {
            let i = a.bones.get_index_of(b);
            if i.is_none() {
                warn.add(format!("spring \"{}\" names the bone \"{b}\", which the armature does not have", c.name));
            }
            i
        }).collect();
        let long: f32 = found.iter().map(|i| a.bones[*i].length()).sum();
        let f = |v: f32, or: f32| if v.is_finite() { v } else { or };
        let colliders: Vec<Ball> = c.colliders.iter().filter_map(|k| {
            let bone = a.bones.get_index_of(&k.bone);
            if bone.is_none() {
                warn.add(format!("a collider of the spring \"{}\" is on the bone \"{}\", which the armature does not have", c.name, k.bone));
            }
            Some(Ball { bone: bone?, follows: None, a: k.offset, b: k.tail, radius: f(k.radius, 0.0).max(0.0), leg: limbs.contains(&bone) }).filter(|b| b.a.is_finite() && b.b.is_finite())
        }).collect();
        for (n, i) in found.iter().enumerate() {
            if list.iter().any(|j| j.1.bone == *i) {
                warn.add(format!("the bone \"{}\" is in two springs; the first one counts", a.bones.get_index(*i).unwrap().0));
                continue;
            }
            let (name, b) = a.bones.get_index(*i).unwrap();
            // up to the next bone of the chain, which may not be where this one's tail is drawn
            let next = found.get(n + 1).map(|i| &a.bones[*i]).filter(|b| b.parent.as_deref() == Some(name) && (b.head - a.bones[*i].head).length() > 1e-5);
            let end = next.map_or(b.tail, |b| b.head);
            let tail = b.rest_rotation().conjugate() * (end - b.head);
            let tail = if tail.length() > 1e-5 { tail } else { Vec3::Y * 0.02 };
            list.push((depth(a, b), Joint {
                bone: *i,
                tail,
                above: None,
                top: 0,
                stiffness: f(c.stiffness, 1.0).clamp(0.0, 100.0),
                drag: f(c.drag, 0.4).clamp(0.01, 1.0),
                pull: if c.gravity_dir.is_finite() { c.gravity_dir.normalize_or_zero() * f(c.gravity, 0.0).clamp(-100.0, 100.0) } else { Vec3::ZERO },
                air: f(c.air, 1.0).clamp(0.0, 4.0),
                radius: f(c.radius, 0.0).max(0.0),
                chain: long,
                colliders: colliders.clone(),
                limit: ((a.bones[found[0]].head - body).truncate().try_normalize()).filter(|_| c.limit > 0.0).map(|o| (b.rest_rotation().conjugate() * o.extend(0.0), if n == 0 { c.limit.to_radians() } else { AFTER.min(2.0 * c.limit.to_radians().powi(2)) })),
                hang: hips.filter(|_| c.hang).map(|h| {
                    let top = a.bones[found[0]].head;
                    let own = around(top);
                    let (mut before, mut after) = (1.0f32, 1.0f32);
                    for t in &tops {
                        let far = (around(*t) - own).rem_euclid(std::f32::consts::TAU);
                        if far > 1e-3 { after = after.min(far) }
                        if std::f32::consts::TAU - far > 1e-3 && far > 1e-3 { before = before.min(std::f32::consts::TAU - far) }
                    }
                    Hang {
                        rest: Affine3A::from_mat4(b.rest_matrix()),
                        from_top: b.head - top,
                        left: 0.5 + 0.5 * ((top.x - a.bones[h].head.x) / wide).clamp(-1.0, 1.0),
                        centre,
                        out: vec3(own.cos(), own.sin(), 0.0),
                        wide: (0.5 * before.max(after)).tan(),
                        level: n,
                        beside: [0; 2],
                    }
                }),
            }));
        }
    }
    list.sort_by_key(|j| j.0);
    let mut out: Vec<Joint> = list.into_iter().map(|j| j.1).collect();
    let place: Vec<usize> = out.iter().map(|j| j.bone).collect();
    let nearest = |bone: usize, and_self: bool| {
        let mut b = bone;
        for n in 0..1000 {
            if let Some(i) = place.iter().position(|p| *p == b).filter(|_| n > 0 || and_self) {
                return Some(i);
            }
            b = a.bones[b].parent.as_ref().and_then(|p| a.bones.get_index_of(p))?;
        }
        None
    };
    for j in &mut out {
        j.above = nearest(j.bone, false);
        for c in &mut j.colliders {
            c.follows = nearest(c.bone, true);
        }
    }
    for i in 0..out.len() {
        out[i].top = out[i].above.map_or(i, |a| out[a].top);
        let Some(h) = &out[i].hang else { continue };
        let far = |k: usize, way: f32| out[k].hang.as_ref().filter(|o| k != i && o.level == h.level).map(|o| (way * (o.out.y.atan2(o.out.x) - h.out.y.atan2(h.out.x))).rem_euclid(std::f32::consts::TAU));
        let next = |way: f32| (0..out.len()).filter_map(|k| Some((far(k, way)?, k))).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(i, |n| n.1);
        let beside = [next(1.0), next(-1.0)];
        out[i].hang.as_mut().unwrap().beside = beside;
    }
    out
}

fn legs(a: &Armature) -> Option<Legs> {
    let role = |r: &str| a.humanoid.get(r).and_then(|b| a.bones.get_index_of(b));
    let thigh = |r: &str| role(r).map(|i| (i, a.bones[i].rest_rotation(), (a.bones[i].tail - a.bones[i].head).normalize_or(Vec3::NEG_Z)));
    let h = role("hips")?;
    Some(Legs { hips: (h, Affine3A::from_mat4(a.bones[h].rest_matrix())), thigh: [thigh("leftUpperLeg")?, thigh("rightUpperLeg")?] })
}
fn pose(joints: &[Joint], legs: Option<&Legs>, i: &SpringInput, time: f32) -> Pose {
    let world = |b: usize| i.object_to_world * i.pose.get(b).copied().unwrap_or(Affine3A::IDENTITY);
    let bone = |b: usize| Trs::of(world(b));
    let mut own: Vec<Trs> = joints.iter().map(|j| bone(j.bone)).collect();
    let mut drapes = vec![None; joints.len()];
    if let Some(l) = legs.filter(|_| joints.iter().any(|j| j.hang.is_some())) {
        let hips = world(l.hips.0) * l.hips.1.inverse();
        let turn = Trs::of(hips).q;
        let up = turn * Vec3::Z;
        // who lies has no skirt that hangs down
        let stands = 1.0 - smoothstep(0.7, 1.1, up.angle_between(Vec3::Z));
        let upright = Quat::from_rotation_arc(up, Vec3::Z) * turn;
        let thigh = l.thigh.map(|(b, rest, down)| bone(b).q * rest.conjugate() * down);
        let lifted = thigh.map(|d| smoothstep(1.15, 1.5, d.angle_between(Vec3::NEG_Z)));
        for ((j, o), d) in joints.iter().zip(&mut own).zip(&mut drapes) {
            let Some(Hang { rest, from_top, left, centre, out, .. }) = &j.hang else { continue };
            // a thigh that is lifted level takes the cloth along; the back only when both are, as on a chair
            let out = upright * *out;
            let ahead = thigh.map(|d| out.dot(vec3(d.x, d.y, 0.0).normalize_or_zero()));
            let behind = 1.0 - smoothstep(-0.3, 0.3, ahead[1] + (ahead[0] - ahead[1]) * left);
            let own = lifted[1] + (lifted[0] - lifted[1]) * left;
            let w = stands * (1.0 - own - (lifted[0].min(lifted[1]) - own) * behind);
            let (s, q, t) = rest.to_scale_rotation_translation();
            let size = hips.matrix3.z_axis.length();
            let hung = Trs { t: hips.transform_point3(t - *from_top) + upright * *from_top * size, q: upright * q, s: s * size };
            *o = Trs::of(o.lerp(&hung, w));
            // who sits has it on the lap
            *d = Some(Drape { centre: hips.transform_point3(*centre), out, share: stands * (1.0 - lifted[0].min(lifted[1])) });
        }
    }
    let fields = Fields::new(&i.fields);
    let blow = |j: &Joint| {
        let x = world(j.bone).transform_point3(j.tail);
        let air = fields.at(x, Vec3::ZERO, time).air;
        // eddies travel with the wind: locks and folds flutter one after the other
        let q = x - air.clamp_length_max(WAVES) * time;
        let v = (air + (noise::curl(q * 1.1, 11) * 0.3 + noise::curl(q * 3.5, 12) * 0.22) * air.length()) * FELT;
        if v.is_finite() { v } else { Vec3::ZERO }
    };
    let wind = if fields.is_empty() { vec![Vec3::ZERO; joints.len()] } else { joints.iter().map(blow).collect() };
    Pose { at: i.object_to_world.translation.into(), wind, joints: own, drapes, balls: joints.iter().map(|j| j.colliders.iter().map(|c| bone(c.bone)).collect()).collect() }
}
/// The largest turn of anything that carries springs or pushes them.
fn turned_by(a: &Pose, b: &Pose) -> f32 {
    let all = |p: &Pose| p.joints.iter().chain(p.balls.iter().flatten()).map(|t| t.q).collect::<Vec<_>>();
    all(a).iter().zip(&all(b)).map(|(a, b)| a.angle_between(*b)).fold(0.0, f32::max)
}
/// The bone turned so that its end points at `tip`.
fn turned(base: Affine3A, tail: Vec3, tip: Vec3) -> Affine3A {
    let (head, axis) = (Vec3::from(base.translation), base.transform_vector3(tail));
    let (Some(from), Some(to)) = (axis.try_normalize(), (tip - head).try_normalize()) else { return base };
    let q = Quat::from_rotation_arc(from, to);
    Affine3A::from_translation(head) * Affine3A::from_quat(q) * Affine3A::from_translation(-head) * base
}
/// World matrices of all joints when their ends are at `tips`.
fn aim(joints: &[Joint], from: &Pose, to: &Pose, at: f32, tips: &[Vec3]) -> Vec<Affine3A> {
    let mut m: Vec<Affine3A> = Vec::with_capacity(joints.len());
    for (i, j) in joints.iter().enumerate() {
        let own = from.joints[i].lerp(&to.joints[i], at);
        let base = match j.above {
            Some(p) => m[p] * from.joints[p].lerp(&to.joints[p], at).inverse() * own,
            None => own,
        };
        m.push(turned(base, j.tail, tips[i]));
    }
    m
}

/// How far out from hanging down a skirt bone of length `l` at `head` must be turned, so that this leg stays inside, also between two chains.
fn over(d: &Drape, wide: f32, head: Vec3, l: f32, leg: &Ball, at: Affine3A, cloth: f32) -> Option<f32> {
    let (p, q) = (at.transform_point3(leg.a), at.transform_point3(leg.b));
    let r = leg.radius * at.matrix3.x_axis.length() + cloth;
    let side = d.out.cross(Vec3::Z).normalize_or_zero();
    let (here, n) = ((head - d.centre).dot(d.out), 8);
    // cloth that starts inside of a lifted thigh comes out of it slowly, it does not stand up
    let way = q - p;
    let ahead = way.dot(d.out) / way.truncate().length().max(1e-6);
    let most = if ahead > 0.0 { (way.angle_between(Vec3::NEG_Z) + MARGIN) * libm::powf(ahead, NARROW) } else { 0.0 } + 0.03;
    (0..=n).filter_map(|i| {
        let c = p.lerp(q, i as f32 / n as f32);
        let to = c - d.centre;
        let beside = (to.dot(side).abs() - wide * to.dot(d.out).max(here)).max(0.0);
        let r = (r * r - beside * beside).max(0.0).sqrt();
        let (a, down) = ((c - head).dot(d.out), head.z - c.z);
        let far = a.hypot(down);
        if r <= 0.0 || far <= (l - r).abs() && l < r + far || far >= l + r { return None }
        // touching with its length, or with its end
        let more = if far >= r && far + r <= l { (r / far).asin() } else { ((l * l + far * far - r * r) / (2.0 * l * far.max(1e-4))).clamp(-1.0, 1.0).acos() };
        Some((a.atan2(down) + more).min(most))
    }).max_by(f32::total_cmp)
}

/// Small steps of `h` seconds from pose `from` to pose `to`. `way`: the speed of a pose that stands still here, but goes on.
fn advance(joints: &[Joint], from: &Pose, to: &Pose, tips: &mut [Tip], n: u32, h: f32, least_drag: f32, way: Vec3) {
    let along = (to.at - from.at) / (n as f32 * h);
    let mut m = aim(joints, from, to, 0.0, &tips.iter().map(|t| t.x).collect::<Vec<_>>());
    let keep: Vec<f32> = joints.iter().map(|j| libm::powf(1.0 - j.drag.max(least_drag), h * 60.0)).collect();
    for k in 1..=n {
        let at = k as f32 / n as f32;
        let poses: Vec<Affine3A> = (0..joints.len()).map(|i| from.joints[i].lerp(&to.joints[i], at)).collect();
        let place = |m: &[Affine3A], i: usize| match joints[i].above {
            Some(p) => m[p] * poses[p].inverse() * poses[i],
            None => poses[i],
        };
        // how far the legs hold each part of a skirt out, and how far it hangs out by itself
        let mut held = vec![[f32::MIN; 2]; joints.len()];
        let mut known = 0;
        for (i, j) in joints.iter().enumerate() {
            if i == known {
                // one ring of bones after the other: the one above is there already
                while known < joints.len() && joints[known].above.is_none_or(|a| a < i) {
                    let (k, j) = (known, &joints[known]);
                    known += 1;
                    let Some((h, (a, b))) = j.hang.as_ref().zip(from.drapes[k].zip(to.drapes[k])) else { continue };
                    let d = Drape { centre: a.centre.lerp(b.centre, at), out: a.out.lerp(b.out, at).normalize_or(a.out), share: a.share + (b.share - a.share) * at };
                    let base = place(&m, k);
                    let (head, axis) = (Vec3::from(base.translation), base.transform_vector3(j.tail));
                    let cloth = j.radius * base.matrix3.x_axis.length();
                    let legs = j.colliders.iter().zip(from.balls[k].iter().zip(&to.balls[k])).filter(|c| c.0.leg);
                    held[k] = [legs.filter_map(|(c, (a, b))| over(&d, h.wide, head, axis.length(), c, a.lerp(b, at), cloth + CLOTH)).fold(f32::MIN, f32::max), axis.dot(d.out).atan2(-axis.z)];
                }
            }
            let base = place(&m, i);
            let (head, axis) = (Vec3::from(base.translation), base.transform_vector3(j.tail));
            let l = axis.length();
            if l < 1e-7 {
                m[i] = base;
                continue;
            }
            let t = &mut tips[i];
            // the air as the bone feels it
            let still = along * (1.0 - j.air) + (from.wind[i].lerp(to.wind[i], at) - way) * j.air;
            let v = still + (t.v - still) * keep[i] + (axis / l * j.stiffness + j.pull) * (60.0 * h);
            let on = |p: Vec3| head + (p - head).normalize_or(axis / l) * l;
            let mut x = on(t.x + v * h);
            let size = base.matrix3.x_axis.length();
            let mut pushed = Vec3::ZERO;
            let drape = from.drapes[i].zip(to.drapes[i]).zip(j.hang.as_ref()).map(|((a, b), h)| (Drape { centre: a.centre.lerp(b.centre, at), out: a.out.lerp(b.out, at).normalize_or(a.out), share: a.share + (b.share - a.share) * at }, h)).filter(|d| d.0.share > 0.0);
            if let Some((d, h)) = &drape {
                let way = x - head;
                let (a, down) = (way.dot(d.out), -way.z);
                let is = a.atan2(down);
                // what lies on a leg takes along what is beside it
                let near = h.beside.map(|k| held[k][0].max(held[k][1]));
                let least = held[i][0].max(0.5 * (near[0] + near[1]) - SLACK);
                let own = held[i][1];
                // cloth is carried by the legs, not thrown: it opens so far and no further, and stays beside its neighbours
                let turn = is.clamp(least.max(own - SINK), least.max(own) + RISE);
                let side = d.out.cross(Vec3::Z).normalize_or_zero();
                let (c, c0) = (way.dot(side), axis.dot(side));
                let c1 = c.clamp(c0 - SIDE * l, c0 + SIDE * l);
                let (sin, cos) = turn.sin_cos();
                let to = side * c1 + (d.out * sin + Vec3::NEG_Z * cos) * (l * l - c1 * c1).max(0.0).sqrt();
                let free = x;
                x = on(x + (head + to - x) * d.share);
                pushed = x - free;
            }
            for round in 0..2 {
                let mut hit = false;
                for (c, (a, b)) in j.colliders.iter().zip(from.balls[i].iter().zip(&to.balls[i])) {
                    let w = a.lerp(b, at);
                    // a collider on a sprung bone swings with it
                    let w = match c.follows.filter(|f| *f < i) {
                        Some(f) => m[f] * poses[f].inverse() * w,
                        None => w,
                    };
                    let (p, q) = (w.transform_point3(c.a), w.transform_point3(c.b));
                    let line = q - p;
                    let along = if line.length_squared() > 1e-12 { ((x - p).dot(line) / line.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
                    let near = p + line * along;
                    let r = c.radius * w.matrix3.x_axis.length() + j.radius * size;
                    let d = x - near;
                    let len = d.length();
                    if len < r {
                        x = on(near + if len > 1e-6 { d / len } else { axis / l } * r);
                        hit = true;
                    }
                }
                if !hit || round == 1 {
                    break;
                }
            }
            if let Some((out, most)) = j.limit {
                let a = axis / l;
                let out = base.transform_vector3(out);
                let out = (out - a * out.dot(a)).normalize_or_zero();
                let way = x - head;
                let turn = way.dot(out).atan2(way.dot(a)).min(most);
                x = head + (a * turn.cos() + out * turn.sin()) * l;
            }
            t.v = ((x - pushed - t.x) / h).clamp_length_max(500.0);
            t.x = x;
            m[i] = turned(base, j.tail, x);
        }
    }
}
/// At rest in a pose that goes along at the speed `way`.
fn settle(joints: &[Joint], p: &Pose, way: Vec3) -> Vec<Tip> {
    let mut tips: Vec<Tip> = joints.iter().zip(&p.joints).map(|(j, b)| Tip { x: b.lerp(b, 0.0).transform_point3(j.tail), v: Vec3::ZERO }).collect();
    for _ in 0..40 {
        advance(joints, p, p, &mut tips, 24, 1.0 / RATE, 0.3, way);
        if tips.iter().all(|t| t.v.length() < 1e-4) {
            break;
        }
    }
    tips.iter_mut().for_each(|t| t.v = way);
    tips
}
fn step(joints: &[Joint], from: &Pose, to: &Pose, tips: &[Tip], fps: f32) -> Vec<Tip> {
    let mut tips = tips.to_vec();
    let mut from = from.clone();
    // a character that is put somewhere else between two frames takes its hair along
    let jumps: Vec<bool> = joints
        .iter()
        .map(|j| {
            let (a, b) = (from.joints[j.top], to.joints[j.top]);
            let way = a.t.distance(b.t);
            way * fps > 40.0 && way > 3.0 * j.chain * b.s.x.abs() || a.q.dot(b.q).abs() < 0.6
        })
        .collect();
    let old = from.joints.clone();
    for (i, j) in joints.iter().enumerate().filter(|(_, j)| jumps[j.top]) {
        let (a, b) = (old[j.top], to.joints[j.top]);
        let jump = Affine3A::from_rotation_translation(b.q, b.t) * Affine3A::from_rotation_translation(a.q, a.t).inverse();
        tips[i] = Tip { x: jump.transform_point3(tips[i].x), v: jump.transform_vector3(tips[i].v) };
        from.joints[i] = to.joints[i];
        from.balls[i] = to.balls[i].clone();
        from.at = to.at;
    }
    let n = (RATE / fps).ceil().clamp(1.0, 2000.0) as u32;
    advance(joints, &from, to, &mut tips, n, 1.0 / (fps * n as f32), 0.0, Vec3::ZERO);
    tips
}
