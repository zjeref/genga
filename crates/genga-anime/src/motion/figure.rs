use super::body::{Body, roles_of};
use genga_core::*;
use genga_eval::{Sample, Skeleton};
use std::sync::Arc;

pub const LEFT: usize = 0;
pub const RIGHT: usize = 1;
/// +1 for the left side, -1 for the right: x points to the character's left.
pub fn sign(side: usize) -> f32 {
    if side == LEFT { 1.0 } else { -1.0 }
}

/// A bone's place and direction in the character's own axes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Joint {
    pub at: Vec3,
    pub turn: Quat,
}

/// The bones that acting needs, by number. Index 0 = left, 1 = right.
#[derive(Clone, Debug, Default)]
pub struct Bones {
    pub hips: usize,
    /// spine, chest, upperChest: those there are
    pub spine: Vec<usize>,
    /// neck and head: those there are
    pub head: Vec<usize>,
    pub eyes: [Option<usize>; 2],
    pub shoulder: [Option<usize>; 2],
    pub arm: [[usize; 3]; 2],
    pub leg: [[usize; 3]; 2],
    pub toes: [Option<usize>; 2],
    /// (bone, finger 0 = thumb .. 4 = little, joint 0 .. 2)
    pub fingers: [Vec<(usize, usize, usize)>; 2],
}

/// Rest measures of one foot, from the ankle, own axes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sole {
    pub heel: Vec3,
    pub ball: Vec3,
    pub toe: Vec3,
    /// around which point it turns when its heel goes up: the joint of the toes, or the tip of a stiff shoe
    pub roll: Vec3,
    /// a shoe that does not bend
    pub stiff: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Sizes {
    /// ground to the top of the head
    pub height: f32,
    /// hip joint to ankle, stretched
    pub leg: f32,
    /// shoulder joint to wrist, stretched
    pub arm: f32,
    /// wrist to middle finger tip
    pub hand: f32,
    /// chin to crown
    pub head: f32,
    pub shoulders: f32,
}

/// A character as the acting code sees it, whatever its rig looks like: x = its left, y = its back,
/// z = up, the origin on the ground between its feet; lengths as in the armature.
pub struct Figure {
    pub name: String,
    pub armature: Arc<Armature>,
    pub body: Body,
    pub bones: Bones,
    pub size: Sizes,
    pub sole: [Sole; 2],
    /// a pose with the heels up leaves the toes flat where they are, as games need it; without it: it turns about the ball on the ground
    pub toes_flat: bool,
    /// where all bones are at rest
    pub rest: Vec<Joint>,
    parent: Vec<Option<usize>>,
    order: Vec<usize>,
    /// own axes -> armature space
    axes: Affine3A,
    /// places on the skin by name: the bone that carries them, and where they are at rest
    pub marks: IndexMap<&'static str, (usize, Vec3)>,
    /// how arms and hands hang when the character was built standing at ease: measured against its clothes
    pub ease: Vec<(usize, Quat)>,
    /// rest directions of each hand: fingers, palm
    pub hand_axes: [[Vec3; 2]; 2],
    /// metres in the world per unit of length here
    pub scale: f32,
    /// what stands between the armature object and an upright character: tilted or scaled rigs
    pub(super) root: Affine3A,
    pub(super) world0: Affine3A,
}

/// One drawing of a character.
#[derive(Clone, Debug)]
pub struct Stance {
    /// where it stands in the world
    pub at: Vec3,
    /// which way it faces, radians; 0 = towards -Y, + = to its left
    pub yaw: f32,
    /// how far the hips are from where they rest, own axes
    pub hips: Vec3,
    /// rotation channel of every bone
    pub turn: Vec<Quat>,
}
impl Stance {
    pub fn front(&self) -> Vec3 {
        facing(self.yaw)
    }
    /// Own axes -> world.
    pub fn place(&self, scale: f32) -> Affine3A {
        Affine3A::from_scale_rotation_translation(Vec3::splat(scale), Quat::from_rotation_z(self.yaw), self.at)
    }
}
pub fn facing(yaw: f32) -> Vec3 {
    vec3(yaw.sin(), -yaw.cos(), 0.0)
}
/// The yaw that faces a direction.
pub fn yaw_of(d: Vec3) -> f32 {
    d.x.atan2(-d.y)
}
/// The same angle within half a turn of `near`.
pub fn near_angle(a: f32, near: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    near + (a - near + PI).rem_euclid(TAU) - PI
}

/// Where an object stands when nothing is animated.
pub(crate) fn static_world(doc: &Doc, name: &str) -> Affine3A {
    let mut m = Affine3A::IDENTITY;
    let mut next = Some(name);
    for _ in 0..32 {
        let Some(o) = next.and_then(|n| doc.objects.get(n)) else { break };
        m = Affine3A::from_mat4(o.matrix_parent_inverse * o.matrix_basis()) * m;
        next = o.parent.as_deref();
        // on a bone: from its tail, as the bone is at rest
        let bone = o.parent_bone.as_ref().zip(next).and_then(|(b, p)| {
            let ObjectData::Armature(a) = &doc.objects.get(p)?.data else { return None };
            let sk = Skeleton::new(doc.armature(a).ok()?);
            let b = sk.find(b)?;
            Some(sk.rest(b) * Affine3A::from_translation(Vec3::Y * sk.length(b)))
        });
        if let Some(b) = bone { m = b * m }
    }
    m
}

impl Figure {
    pub fn new(doc: &Doc, name: &str) -> Result<Figure> {
        let ObjectData::Armature(data) = &doc.object(name)?.data else { return Err(Error::invalid(format!("\"{name}\" is not a character: it has no skeleton"))) };
        let armature = doc.armature(data)?.clone();
        let sk = Skeleton::new(&armature);
        let body = Body::new(&armature, &sk);
        let role = |r: &str| body.roles.get(r).copied();
        let side = |r: &str| [role(&format!("left{r}")), role(&format!("right{r}"))];
        let mut missing = vec![];
        let mut need = |r: &str| role(r).unwrap_or_else(|| { missing.push(r.to_string()); 0 });
        let mut bones = Bones { hips: need("hips"), ..Default::default() };
        for (i, s) in ["left", "right"].into_iter().enumerate() {
            bones.arm[i] = ["UpperArm", "LowerArm", "Hand"].map(|r| need(&format!("{s}{r}")));
            bones.leg[i] = ["UpperLeg", "LowerLeg", "Foot"].map(|r| need(&format!("{s}{r}")));
        }
        need("head");
        if !missing.is_empty() {
            return Err(Error::invalid(format!("\"{name}\" cannot act: its skeleton has no bone for {}. Say which bones these are with armature.edit {{\"object\": \"{name}\", \"humanoid\": {{\"{}\": \"<bone>\"}}}}", missing.join(", "), missing[0])));
        }
        bones.spine = ["spine", "chest", "upperChest"].iter().filter_map(|r| role(r)).collect();
        bones.head = ["neck", "head"].iter().filter_map(|r| role(r)).collect();
        (bones.eyes, bones.shoulder, bones.toes) = (side("Eye"), side("Shoulder"), side("Toes"));
        for (i, s) in ["left", "right"].into_iter().enumerate() {
            for (f, finger) in ["Thumb", "Index", "Middle", "Ring", "Little"].into_iter().enumerate() {
                let joints = if f == 0 { ["Metacarpal", "Proximal", "Distal"] } else { ["Proximal", "Intermediate", "Distal"] };
                bones.fingers[i].extend(joints.iter().enumerate().filter_map(|(k, j)| Some((role(&format!("{s}{finger}{j}"))?, f, k))));
            }
        }

        // own axes: turned, with the origin on the ground below the hips
        let [left, front, up] = body.directions();
        let turn = Quat::from_mat3(&Mat3::from_cols(left, -front, up));
        let own = |p: Vec3| turn.inverse() * p;
        let skin = Skin::new(doc, name, &armature, own);
        let n = armature.bones.len();
        let at = |b: usize| own(armature.bones[b].head);
        let tail = |b: usize| own(armature.bones[b].tail);
        let ankles = [at(bones.leg[LEFT][2]), at(bones.leg[RIGHT][2])];
        let foot = |s: usize| skin.of(&[Some(bones.leg[s][2]), bones.toes[s]]);
        let feet = [foot(LEFT), foot(RIGHT)];
        let ground = feet.iter().flatten().map(|p| p.z).reduce(f32::min).unwrap_or_else(|| {
            let toes = [0, 1].map(|s| bones.toes[s].map_or(tail(bones.leg[s][2]), &at).z);
            toes[0].min(toes[1]).min(ankles[0].z - 0.02) - 0.1 * (ankles[0].z - toes[0]).abs()
        });
        let middle = (ankles[0] + ankles[1]) / 2.0;
        let leg = (0..2).map(|s| at(bones.leg[s][0]).distance(at(bones.leg[s][1])) + at(bones.leg[s][1]).distance(ankles[s])).sum::<f32>() / 2.0;
        // the armature's own origin when it lies between the feet, as it should
        let origin = if middle.truncate().length() < 0.35 * leg { vec3(0.0, 0.0, ground) } else { middle.with_z(ground) };
        let axes = Affine3A::from_rotation_translation(turn, turn * origin);
        let inner = axes.inverse();
        let rest: Vec<Joint> = (0..n).map(|b| Joint { at: at(b) - origin, turn: (turn.inverse() * Quat::from_mat3a(&sk.rest(b).matrix3)).normalize() }).collect();
        let sole = [0, 1].map(|s| {
            let ankle = ankles[s];
            let ball_bone = bones.toes[s].map(&at);
            let low: Vec<Vec3> = feet[s].iter().filter(|p| p.z < ground + 0.35 * (ankle.z - ground).max(0.02 * leg)).copied().collect();
            let length = 0.27 * leg;
            let (back, tip) = if low.len() > 8 {
                (low.iter().map(|p| p.y).fold(f32::MIN, f32::max), low.iter().map(|p| p.y).fold(f32::MAX, f32::min))
            } else {
                (ankle.y + 0.25 * length, ankle.y - 0.75 * length)
            };
            let x = ball_bone.map_or(ankle.x, |b| b.x);
            let ball = ball_bone.map_or(tip + 0.3 * (back - tip), |b| b.y).clamp(tip, back);
            let on = |x: f32, y: f32| vec3(x, y, ground) - ankle;
            // stand on the pads, not on the rounded ends of the shoe
            // toes that hold no skin do not bend anything
            let ahead = |p: &Vec3| p.z < ground + 0.35 * (ankle.z - ground).max(0.02 * leg) && p.y < tip + 0.3 * (back - tip);
            let (all, own) = (low.iter().filter(|p| ahead(p)).count(), skin.of(&[bones.toes[s]]).iter().filter(|p| ahead(p)).count());
            let stiff = low.len() > 8 && own * 3 < all;
            let toe = on(x, tip + 0.05 * (back - tip));
            Sole { heel: on(ankle.x, back - 0.08 * (back - tip)), ball: on(x, ball), toe, roll: if stiff { toe } else { ball_bone.map_or(on(x, ball), |b| b - ankle) }, stiff }
        });

        let world0 = static_world(doc, name);
        let up_world = world0 * axes;
        let scale = up_world.matrix3.determinant().abs().cbrt().max(1e-6);
        let mut f = Figure {
            name: name.into(), body, rest, axes, sole, bones, toes_flat: false,
            parent: (0..n).map(|b| sk.parent(b)).collect(),
            order: sk.order().to_vec(),
            size: Sizes { leg, ..Default::default() },
            marks: IndexMap::new(),
            hand_axes: Default::default(),
            ease: vec![],
            scale,
            root: Affine3A::IDENTITY,
            world0,
            armature: armature.clone(),
        };
        f.ease = f.hanging(&doc.object(name)?.pose);
        let (at0, yaw0) = f.root_of(&world0);
        f.root = Affine3A::from_rotation_translation(Quat::from_rotation_z(yaw0), at0).inverse() * world0;
        f.measure(&skin, origin, |p| inner.transform_point3(p));
        Ok(f)
    }

    fn measure(&mut self, skin: &Skin, origin: Vec3, to_own: impl Fn(Vec3) -> Vec3) {
        let b = self.bones.clone();
        let arm = &self.armature.clone();
        let tail = |i: usize| to_own(arm.bones[i].tail);
        let at = |i: usize| self.rest[i].at;
        let shift = |v: Vec<Vec3>| -> Vec<Vec3> { v.into_iter().map(|p| p - origin).collect() };
        let head = *b.head.last().unwrap();
        let mut size = Sizes { leg: self.size.leg, ..Default::default() };
        size.arm = (0..2).map(|s| at(b.arm[s][0]).distance(at(b.arm[s][1])) + at(b.arm[s][1]).distance(at(b.arm[s][2]))).sum::<f32>() / 2.0;
        size.shoulders = (at(b.arm[LEFT][0]).x - at(b.arm[RIGHT][0]).x).abs();
        let mut marks: IndexMap<&'static str, (usize, Vec3)> = IndexMap::new();

        // the head, from its skin if there is any: hair that hangs on its own bones does not count
        let face = shift(skin.of(&[Some(head), b.eyes[0], b.eyes[1]]));
        let base = at(head);
        let top = face.iter().map(|p| p.z).fold(f32::MIN, f32::max).max(if face.len() < 50 { tail(head).z } else { f32::MIN });
        let eyes = match b.eyes {
            [Some(l), Some(r)] => (at(l) + at(r)) / 2.0,
            _ => vec3(base.x, base.y - 0.3 * (top - base.z), base.z + 0.42 * (top - base.z)),
        };
        let front = |z: f32, w: f32| face.iter().filter(|p| (p.z - z).abs() < 0.035 * (top - base.z) && (p.x - base.x).abs() < w).map(|p| p.y).reduce(f32::min);
        let tall = (top - base.z).max(1e-3);
        let mid = front(eyes.z, 0.12 * tall).unwrap_or(base.y - 0.45 * tall);
        let depth = (base.y - mid).max(0.1 * tall);
        // down the profile until it falls back under the chin
        let mut chin = base.z.min(eyes.z - 0.25 * tall);
        if face.len() > 50 {
            let mut z = eyes.z;
            while z > base.z - 0.4 * tall {
                match front(z, 0.12 * tall) {
                    Some(y) if y < mid + 0.45 * depth => chin = z,
                    _ => break,
                }
                z -= 0.02 * tall;
            }
        }
        let low = eyes.z - chin;
        let wide = |z: f32| face.iter().filter(|p| (p.z - z).abs() < 0.05 * tall && p.y > mid + 0.3 * depth).map(|p| (p.x - base.x).abs()).fold(0.0, f32::max);
        let half = Some(wide(eyes.z - 0.15 * low)).filter(|w| *w > 0.05 * tall).unwrap_or(0.38 * tall);
        let mut mark = |name, bone, p: Vec3| { marks.insert(name, (bone, p)); };
        let on = |x: f32, z: f32| vec3(base.x + x, front(z, 0.12 * tall).unwrap_or(mid) + if x == 0.0 { 0.0 } else { 0.35 * depth }, z);
        mark("eyes", head, vec3(base.x, mid, eyes.z));
        for (s, name) in ["eyeL", "eyeR"].into_iter().enumerate() {
            // the bone lies deep in the head and not always behind the iris that it turns
            let iris = shift(skin.of(&[b.eyes[s]]));
            let (lo, hi) = iris.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
            let p = if iris.len() >= 6 { (lo + hi) / 2.0 } else { b.eyes[s].map_or(vec3(base.x + sign(s) * 0.4 * half, 0.0, eyes.z), at) };
            mark(name, head, vec3(p.x, on(0.0, chin + 0.62 * low).y + 0.09 * (top - chin), p.z));
        }
        mark("chin", head, on(0.0, chin + 0.04 * tall));
        mark("mouth", head, on(0.0, chin + 0.36 * low));
        mark("nose", head, on(0.0, chin + 0.62 * low));
        mark("forehead", head, on(0.0, eyes.z + 0.55 * low));
        mark("crown", head, vec3(base.x, base.y, top));
        mark("nape", head, vec3(base.x, base.y + 0.45 * depth, eyes.z));
        for (s, [cheek, ear, temple]) in [["cheekL", "earL", "templeL"], ["cheekR", "earR", "templeR"]].into_iter().enumerate() {
            let x = sign(s) * half;
            mark(cheek, head, on(0.6 * x, chin + 0.42 * low));
            mark(ear, head, vec3(base.x + x, base.y, eyes.z - 0.2 * low));
            mark(temple, head, on(0.8 * x, eyes.z + 0.4 * low));
        }
        size.head = top - chin;
        size.height = top;

        // the trunk
        let chest = *b.spine.last().unwrap_or(&b.hips);
        let trunk = shift(skin.of(&b.spine.iter().map(|b| Some(*b)).chain([Some(b.hips), b.shoulder[0], b.shoulder[1], Some(b.leg[0][0]), Some(b.leg[1][0])]).collect::<Vec<_>>()));
        let neck = at(b.head[0]);
        let (hip, sh) = (at(b.hips), size.shoulders);
        let skin_y = |x: f32, z: f32, back: bool| {
            let near = trunk.iter().filter(|p| (p.z - z).abs() < 0.12 * sh && (p.x - x).abs() < 0.14 * sh).map(|p| p.y);
            if back { near.reduce(f32::max).unwrap_or(neck.y + 0.25 * sh) } else { near.reduce(f32::min).unwrap_or(neck.y - 0.32 * sh) }
        };
        let level = |t: f32| hip.z + t * (neck.z - hip.z);
        let mut mark = |name, bone, p: Vec3| { marks.insert(name, (bone, p)); };
        let belly = *b.spine.first().unwrap_or(&b.hips);
        mark("throat", chest, vec3(neck.x, skin_y(neck.x, level(0.93), false), level(0.93)));
        mark("chest", chest, vec3(neck.x, skin_y(neck.x, level(0.72), false), level(0.72)));
        mark("heart", chest, vec3(neck.x + 0.16 * sh, skin_y(0.16 * sh, level(0.7), false), level(0.7)));
        mark("belly", belly, vec3(hip.x, skin_y(hip.x, level(0.22), false), level(0.22)));
        mark("back", belly, vec3(hip.x, skin_y(hip.x, level(0.2), true), level(0.2)));
        for (s, [side, front, shoulder, elbow, wrist, knee]) in [["hipL", "pocketL", "shoulderL", "elbowL", "wristL", "kneeL"], ["hipR", "pocketR", "shoulderR", "elbowR", "wristR", "kneeR"]].into_iter().enumerate() {
            let z = level(0.12);
            let x = trunk.iter().filter(|p| (p.z - z).abs() < 0.1 * sh).map(|p| (p.x - hip.x) * sign(s)).fold(0.0, f32::max);
            let x = if x > 0.1 * sh { x.min(0.75 * sh) } else { 0.42 * sh };
            mark(side, b.hips, vec3(hip.x + sign(s) * x, hip.y, z));
            mark(front, b.hips, vec3(hip.x + sign(s) * 0.75 * x, skin_y(sign(s) * 0.6 * x, z, false), z));
            let arm = b.arm[s];
            mark(shoulder, b.shoulder[s].unwrap_or(chest), at(arm[0]) + vec3(0.0, 0.0, 0.18 * sh));
            mark(elbow, arm[1], at(arm[1]));
            mark(wrist, arm[2], at(arm[2]));
            let k = at(b.leg[s][1]);
            let shin = shift(skin.of(&[Some(b.leg[s][0]), Some(b.leg[s][1])]));
            let y = shin.iter().filter(|p| (p.z - k.z).abs() < 0.04 * size.leg).map(|p| p.y).reduce(f32::min).unwrap_or(k.y - 0.07 * size.leg);
            mark(knee, b.leg[s][1], vec3(k.x, y, k.z));
        }

        // hands
        for s in 0..2 {
            let hand = b.arm[s][2];
            let finger = |f: usize, k: usize| b.fingers[s].iter().find(|x| x.1 == f && x.2 == k).map(|x| x.0);
            let d = (tail(hand) - at(hand)).try_normalize().unwrap_or((at(hand) - at(b.arm[s][1])).normalize_or(Vec3::NEG_Z));
            let d = finger(2, 0).map_or(d, |m| (at(m) - at(hand)).normalize_or(d));
            let square = |v: Vec3| (v - d * v.dot(d)).normalize_or(d.any_orthonormal_vector());
            let thumb = match (finger(1, 0), finger(4, 0).or(finger(3, 0))) {
                (Some(i), Some(l)) => square(at(i) - at(l)),
                _ => {
                    let arm = (at(b.arm[s][1]) - at(b.arm[s][0])).normalize_or(Vec3::NEG_Z);
                    square(Quat::from_rotation_arc(arm, d) * Vec3::NEG_Y)
                }
            };
            self.hand_axes[s] = [d, d.cross(thumb) * sign(s)];
            let tip = (0..3).rev().find_map(|k| finger(2, k)).map(&tail);
            let long = tip.map_or(1.7 * tail(hand).distance(at(hand)), |t| t.distance(at(hand)));
            let long = if (0.2 * size.arm..0.7 * size.arm).contains(&long) { long } else { 0.33 * size.arm };
            size.hand += long / 2.0;
            let [palm, tip] = if s == LEFT { ["palmL", "fingerL"] } else { ["palmR", "fingerR"] };
            marks.insert(palm, (hand, at(hand) + d * 0.45 * long + self.hand_axes[s][1] * 0.13 * long));
            marks.insert(tip, (hand, at(hand) + d * long));
        }
        self.size = size;
        self.marks = marks;
    }

    /// The arms of a pose, if they hang down.
    fn hanging(&self, pose: &genga_core::Pose) -> Vec<(usize, Quat)> {
        let mut s = Stance { at: Vec3::ZERO, yaw: 0.0, hips: Vec3::ZERO, turn: vec![Quat::IDENTITY; self.rest.len()] };
        let turns: Vec<(usize, Quat)> = self.arm_bones().into_iter().filter_map(|b| Some((b, pose.bones.get(self.bone_name(b))?.rotation().normalize()))).filter(|(_, q)| q.angle_between(Quat::IDENTITY) > 0.01).collect();
        for (b, q) in &turns { s.turn[*b] = *q }
        let j = self.joints(&s);
        let down = |i: usize| { let [u, l, h] = self.bones.arm[i]; (j[l].at - j[u].at).normalize_or(Vec3::Z).z < -0.93 && (j[h].at - j[l].at).normalize_or(Vec3::Z).z < -0.85 };
        if !turns.is_empty() && down(LEFT) && down(RIGHT) { turns } else { vec![] }
    }

    /// Armature space -> own axes.
    pub fn own(&self, p: Vec3) -> Vec3 {
        self.axes.inverse().transform_point3(p)
    }
    pub fn bone_name(&self, b: usize) -> &str {
        self.armature.bones.get_index(b).unwrap().0
    }
    /// All bones, parents first.
    pub fn order(&self) -> &[usize] {
        &self.order
    }
    pub fn parent(&self, b: usize) -> Option<usize> {
        self.parent[b]
    }
    /// Is `b` the bone `top` or somewhere below it?
    pub fn below(&self, mut b: usize, top: usize) -> bool {
        loop {
            if b == top { return true }
            match self.parent[b] { Some(p) => b = p, None => return false }
        }
    }

    /// Place and direction of a character whose armature object has this world matrix.
    pub fn root_of(&self, world: &Affine3A) -> (Vec3, f32) {
        let m = *world * self.axes;
        (m.translation.into(), yaw_of(-Vec3::from(m.matrix3.y_axis)))
    }
    /// The armature object's world matrix for a stance.
    pub fn world(&self, s: &Stance) -> Affine3A {
        Affine3A::from_rotation_translation(Quat::from_rotation_z(s.yaw), s.at) * self.root
    }
    /// At rest where the character stands in the document.
    pub fn at_rest(&self) -> Stance {
        let (at, yaw) = self.root_of(&self.world0);
        Stance { at, yaw, hips: Vec3::ZERO, turn: vec![Quat::IDENTITY; self.rest.len()] }
    }
    /// What an evaluated armature looks like.
    pub fn read(&self, s: &Sample) -> Stance {
        let (at, yaw) = self.root_of(&s.matrix_world);
        let bone = |b: usize| s.object.pose.bones.get(self.bone_name(b));
        let hips = bone(self.bones.hips).map_or(Vec3::ZERO, |b| self.rest[self.bones.hips].turn * b.location);
        Stance { at, yaw, hips, turn: (0..self.rest.len()).map(|b| bone(b).map_or(Quat::IDENTITY, |b| b.rotation().normalize())).collect() }
    }
    /// The location channel of the hips.
    pub(super) fn hips_channel(&self, s: &Stance) -> Vec3 {
        self.rest[self.bones.hips].turn.inverse() * s.hips
    }

    /// Where a bone is when it does nothing itself.
    fn carried(&self, b: usize, j: &[Joint]) -> Joint {
        match self.parent[b] {
            Some(p) => {
                let d = j[p].turn * self.rest[p].turn.inverse();
                Joint { at: j[p].at + d * (self.rest[b].at - self.rest[p].at), turn: (d * self.rest[b].turn).normalize() }
            }
            None => self.rest[b],
        }
    }
    /// All bones of a stance, own axes.
    pub fn joints(&self, s: &Stance) -> Vec<Joint> {
        let mut j = self.rest.clone();
        for &b in &self.order {
            let c = self.carried(b, &j);
            j[b] = Joint { at: c.at + if b == self.bones.hips { s.hips } else { Vec3::ZERO }, turn: (c.turn * s.turn[b]).normalize() };
        }
        j
    }
    /// Turn a bone so that it stands as `turn` in the character's axes, whatever its parents do.
    pub fn aim(&self, s: &mut Stance, j: &mut Vec<Joint>, b: usize, turn: Quat) {
        s.turn[b] = (self.carried(b, j).turn.inverse() * turn).normalize();
        *j = self.joints(s);
    }
    /// A point that a bone carries: where it is now, given where it is at rest.
    pub fn carry(&self, j: &[Joint], bone: usize, rest: Vec3) -> Vec3 {
        j[bone].at + j[bone].turn * self.rest[bone].turn.inverse() * (rest - self.rest[bone].at)
    }
    /// A named place on the body, own axes.
    pub fn mark(&self, j: &[Joint], name: &str) -> Option<Vec3> {
        self.marks.get(name).map(|(b, p)| self.carry(j, *b, *p))
    }
    /// How far a bone is turned from rest, seen in the character's axes.
    pub fn turned(&self, j: &[Joint], b: usize) -> Quat {
        j[b].turn * self.rest[b].turn.inverse()
    }
    /// The lowest point of a foot, own axes.
    pub fn sole_low(&self, j: &[Joint], side: usize) -> f32 {
        let f = self.bones.leg[side][2];
        let r = self.turned(j, f);
        let s = &self.sole[side];
        [s.heel, s.ball, s.toe].iter().map(|p| (j[f].at + r * *p).z).fold(f32::MAX, f32::min)
    }
    /// The bones that a layer of arm movement may touch.
    pub fn arm_bones(&self) -> Vec<usize> {
        let b = &self.bones;
        (0..2).flat_map(|s| b.shoulder[s].into_iter().chain(b.arm[s]).chain(b.fingers[s].iter().map(|f| f.0))).collect()
    }
}

/// Setting a stance in words: angles in degrees as in `pose.set`.
impl Figure {
    pub fn set(&self, s: &mut Stance, bone: usize, deg: [f32; 3]) {
        s.turn[bone] = self.body.turn(bone, deg);
    }
    /// [bend, lean, turn] of a run of bones, shared out; the later ones do a little more.
    fn share(&self, s: &mut Stance, bones: &[usize], deg: [f32; 3]) {
        let total: f32 = (0..bones.len()).map(|i| 1.0 + 0.4 * i as f32).sum();
        for (i, b) in bones.iter().enumerate() {
            let w = (1.0 + 0.4 * i as f32) / total;
            self.set(s, *b, deg.map(|d| d * w));
        }
    }
    pub fn spine(&self, s: &mut Stance, deg: [f32; 3]) {
        self.share(s, &self.bones.spine, deg);
    }
    pub fn head(&self, s: &mut Stance, deg: [f32; 3]) {
        self.share(s, &self.bones.head, deg);
    }
    /// Upper arm [raise, forward, twist] and forearm [bend, twist].
    pub fn arm_angles(&self, s: &mut Stance, side: usize, upper: [f32; 3], fore: [f32; 2]) {
        let [u, l, _] = self.bones.arm[side];
        self.set(s, u, upper);
        self.set(s, l, [fore[0], 0.0, fore[1]]);
    }
    /// How far a hanging arm has to stand off so that the hand clears the hip, degrees.
    pub fn arm_clear(&self, side: usize) -> f32 {
        let upper = self.bones.arm[side][0];
        if let Some((_, q)) = self.ease.iter().find(|e| e.0 == upper) { return self.body.angles(upper, *q)[0].clamp(0.0, 40.0) }
        let hip = self.marks.get(["hipL", "hipR"][side]).map_or(0.0, |m| m.1.x * sign(side));
        let shoulder = self.rest[self.bones.arm[side][0]].at.x * sign(side);
        ((hip + 0.12 * self.size.hand - shoulder) / (self.size.arm + 0.4 * self.size.hand)).clamp(0.0, 0.7).asin().to_degrees() + 4.0
    }
    /// The bone of a role like "neck", if there is one.
    pub fn role(&self, r: &str) -> Option<usize> {
        self.body.roles.get(r).copied()
    }
    /// Mix two stances bone by bone; `t` above 1 overshoots.
    pub fn mix(&self, a: &Stance, b: &Stance, t: f32) -> Stance {
        let t1 = |x: f32, y: f32| x + (y - x) * t;
        Stance { at: a.at + (b.at - a.at) * t, yaw: t1(a.yaw, near_angle(b.yaw, a.yaw)), hips: a.hips + (b.hips - a.hips) * t, turn: a.turn.iter().zip(&b.turn).map(|(a, b)| turn_part(*a, *b, t)).collect() }
    }
}
/// slerp that may go past its ends.
pub fn turn_part(a: Quat, b: Quat, t: f32) -> Quat {
    let b = if a.dot(b) < 0.0 { -b } else { b };
    if (0.0..=1.0).contains(&t) {
        return a.slerp(b, t);
    }
    let d = a.inverse() * b;
    let (axis, angle) = d.normalize().to_axis_angle();
    (a * Quat::from_axis_angle(axis, angle * t)).normalize()
}

/// Points of the character's meshes at rest, sorted by the bone that holds them most.
pub(crate) struct Skin {
    of: IndexMap<usize, Vec<Vec3>>,
    /// what a bone holds together with a neighbour that holds more of it
    shared: IndexMap<usize, Vec<Vec3>>,
}
impl Skin {
    pub(crate) fn new(doc: &Doc, rig: &str, a: &Armature, own: impl Fn(Vec3) -> Vec3) -> Skin {
        let home = static_world(doc, rig).inverse();
        let mut of: IndexMap<usize, Vec<Vec3>> = IndexMap::new();
        let mut shared: IndexMap<usize, Vec<Vec3>> = IndexMap::new();
        let hands = crate::game::hand_bones(a);
        for (n, o) in &doc.objects {
            let bound = o.modifiers.iter().any(|m| matches!(&m.kind, ModifierKind::Armature { object, .. } if object.as_deref() == Some(rig)));
            let hung = o.parent.as_deref() == Some(rig);
            if !(bound || hung) {
                continue;
            }
            let Ok(m) = doc.mesh_of(n) else { continue };
            let to = home * static_world(doc, n);
            if let (false, Some(b)) = (bound, o.parent_bone.as_ref().and_then(|b| a.bones.get_index_of(b))) {
                // what is held is no part of the body
                if o.parent_bone.as_ref().is_some_and(|b| hands.contains(b)) { continue }
                of.entry(b).or_default().extend(m.positions.iter().map(|p| own(to.transform_point3(*p))));
                continue;
            }
            let groups: Vec<Option<usize>> = m.vertex_groups.iter().map(|g| a.bones.get_index_of(g)).collect();
            for (v, p) in m.positions.iter().enumerate() {
                let most = m.deform.of(v).iter().max_by(|a, b| a.weight.total_cmp(&b.weight));
                if let Some(b) = most.and_then(|w| *groups.get(w.group as usize)?) {
                    of.entry(b).or_default().push(own(to.transform_point3(*p)));
                    for w in m.deform.of(v).iter().filter(|w| w.weight > 0.15) {
                        if let Some(c) = groups.get(w.group as usize).copied().flatten().filter(|c| *c != b) { shared.entry(c).or_default().push(own(to.transform_point3(*p))) }
                    }
                }
            }
        }
        Skin { of, shared }
    }
    pub(crate) fn shared(&self, bone: usize) -> &[Vec3] {
        self.shared.get(&bone).map_or(&[], |v| v)
    }
    pub(crate) fn of(&self, bones: &[Option<usize>]) -> Vec<Vec3> {
        bones.iter().flatten().filter_map(|b| self.of.get(b)).flatten().filter(|p| p.is_finite()).copied().collect()
    }
}

/// The character meant by a call: its armature by name, by one of its meshes, or by a collection or
/// empty of that name.
pub fn find(doc: &Doc, name: &str) -> Result<String> {
    let is_rig = |n: &str| doc.objects.get(n).is_some_and(|o| matches!(&o.data, ObjectData::Armature(_)));
    if is_rig(name) {
        return Ok(name.into());
    }
    let human = |n: &str| matches!(&doc.objects[n].data, ObjectData::Armature(a) if doc.armature(a).is_ok_and(|a| !roles_of(a).is_empty()));
    let rigs: Vec<&str> = doc.objects.keys().filter(|n| is_rig(n)).map(|n| &**n).collect();
    let plain = |s: &str| s.to_lowercase();
    if let Some(o) = doc.objects.get(name) {
        let by = o.modifiers.iter().find_map(|m| match &m.kind { ModifierKind::Armature { object, .. } => object.clone(), _ => None }).or(o.parent.clone());
        if let Some(r) = by.filter(|r| is_rig(r)) {
            return Ok(r);
        }
        if let Some(r) = doc.with_descendants(name).into_iter().find(|n| is_rig(n)) {
            return Ok(r);
        }
    }
    if doc.collections.contains_key(name) {
        if let Some(r) = doc.collection_objects(name).into_iter().find(|n| is_rig(n)) {
            return Ok(r);
        }
    }
    if let Some(r) = rigs.iter().find(|r| plain(r) == plain(name)) {
        return Ok(r.to_string());
    }
    let people: Vec<&str> = rigs.into_iter().filter(|r| human(r)).collect();
    if people.is_empty() {
        return Err(Error::invalid(format!("\"{name}\" is not a character, and there are none in the scene yet: character.create makes one, file.import brings one in (.vrm, .glb, .fbx)")));
    }
    Err(Error::not_found("character", name, people))
}
