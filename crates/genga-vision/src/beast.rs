//! Animals with four legs: where their joints are, and the skeleton for them, from the shape of the mesh alone.

use crate::{joints::*, views::*, *};
use genga_core::glam::FloatExt;
use genga_core::*;
use genga_geo::{bvh::MeshBvh, limbs::*};

/// Names that a person or agent may give in `points`. neck = where the neck leaves the back, tail = its root.
pub const NAMES: &[&str] = &[
    "leftEye", "rightEye", "nose", "neck", "tail", "leftElbow", "leftWrist", "leftFrontPaw", "rightElbow", "rightWrist", "rightFrontPaw", "leftKnee", "leftHeel", "leftHindPaw", "rightKnee", "rightHeel", "rightHindPaw",
    "tailTip", "leftEar", "rightEar",
];
const NOSE: usize = 2;
const NECK: usize = 3;
const TAIL: usize = 4;
const FRONT: [[usize; 3]; 2] = [[5, 6, 7], [8, 9, 10]];
const HIND: [[usize; 3]; 2] = [[11, 12, 13], [14, 15, 16]];
const TIP: usize = 17;
const EAR: [usize; 2] = [18, 19];

fn mirrored(i: usize) -> usize {
    match i {
        0 | 1 => 1 - i,
        5..=7 | 11..=13 => i + 3,
        8..=10 | 14..=16 => i - 3,
        18 | 19 => if i % 2 == 0 { i + 1 } else { i - 1 },
        _ => i,
    }
}

/// What was found, in world space.
pub struct Beast {
    pub at: Vec<Option<Spot>>,
    pub front: Vec3,
    pub sure: f32,
    /// a point on the plane between two halves that are mirror images, if there is one
    pub halves: Option<Vec3>,
}

/// Find the joints from the shape alone: four feet on the ground, a back between them, a head at the higher end, a tail at
/// the other. The front is -Y unless the other end is clearly the head.
pub fn shape(b: &Body, whole: &Mesh) -> Result<Beast> {
    let bounds = whole.bounds();
    let (size, height) = (bounds.size(), bounds.size().z.max(1e-5));
    let halves = halves(b).filter(|(_, n)| {
        // a table has a plane across as well: the body lies along the longer side
        let reach = |d: Vec3| { let (lo, hi) = whole.positions.iter().map(|p| p.dot(d)).fold((f32::MAX, f32::MIN), |a, x| (a.0.min(x), a.1.max(x))); hi - lo };
        reach(vec3(-n.y, n.x, 0.0)) > 0.8 * reach(*n)
    });
    let along = halves.map_or(if size.x > 1.5 * size.y { Vec3::X } else { Vec3::Y }, |(_, n)| vec3(-n.y, n.x, 0.0));
    let along = if along.y > 0.0 || along.y == 0.0 && along.x < 0.0 { -along } else { along };
    let tris: Vec<[u32; 3]> = whole.triangulate().0.iter().map(|t| t.map(|c| whole.corner_verts[c as usize])).collect();
    let center = halves.map_or(bounds.center(), |h| h.0).with_z(bounds.min.z);
    let mut out = Beast { at: vec![None; NAMES.len()], front: along, sure: 0.0, halves: halves.map(|h| h.0) };
    for turned in [false, true] {
        let front = if turned { -along } else { along };
        let place = Affine3A::from_rotation_translation(Quat::from_rotation_z(front.x.atan2(-front.y)), center);
        let to = place.inverse();
        let at: Vec<Vec3> = whole.positions.iter().map(|p| to.transform_point3(*p)).collect();
        let skin = Skin::new(&at, &tris);
        let long = at.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.y), a.1.max(p.y)));
        let long = (long.1 - long.0).max(1e-5);
        let Some((feet, sure)) = [0.04, 0.02, 0.07, 0.11, 0.16].iter().filter_map(|k| four(&skin, k * height, long)).max_by(|a, b| a.1.total_cmp(&b.1)) else { return Ok(out) };
        let (fore, hind) = ((feet[0].y + feet[1].y) / 2.0, (feet[2].y + feet[3].y) / 2.0);
        if !turned {
            // the head is high and big, a tail is thin or hangs
            let mut ends = [0.0f32; 2];
            for t in &tris {
                let [a, b, c] = t.map(|v| at[v as usize]);
                let (m, area) = ((a + b + c) / 3.0, (b - a).cross(c - a).length());
                if m.y < fore { ends[0] += area * (m.z / height).powi(2) } else if m.y > hind { ends[1] += area * (m.z / height).powi(2) }
            }
            if ends[1] > 1.6 * ends[0] { continue; }
        }
        let f = Flesh { bvh: MeshBvh::new(&Mesh::from_polygons(at.clone(), &tris, &[])?), skin, height };
        let marks = ends(&f, &feet, fore, hind, long, halves.is_some());
        let mut put = |i: usize, q: Option<Vec3>| out.at[i] = q.map(|q| Spot { at: place.transform_point3(q), sure });
        put(NOSE, marks[0]);
        put(NECK, marks[1]);
        put(TAIL, marks[2]);
        for (i, q) in [FRONT[0][2], FRONT[1][2], HIND[0][2], HIND[1][2]].into_iter().zip(feet) { put(i, Some(q)); }
        out.front = front;
        out.sure = sure;
        break;
    }
    Ok(out)
}
/// The four feet: front left, front right, hind left, hind right, and how well they fit an animal.
fn four(skin: &Skin, level: f32, long: f32) -> Option<([Vec3; 4], f32)> {
    let mut l: Vec<(Vec3, f32)> = skin.groups(|q| q.z < level).iter().filter(|g| g.len() > 2).map(|g| {
        let b = Aabb::from_points(&g.iter().map(|v| skin.at[*v as usize]).collect::<Vec<_>>());
        (b.center().with_z(0.0), b.size().x + b.size().y)
    }).collect();
    // the toes of one paw
    while let Some((i, j)) = (0..l.len()).flat_map(|i| (0..i).map(move |j| (i, j))).find(|(i, j)| l[*i].0.distance(l[*j].0) < 0.05 * long) {
        let a = l.remove(i);
        let b = &mut l[j];
        *b = ((a.0 * a.1 + b.0 * b.1) / (a.1 + b.1).max(1e-9), a.1 + b.1);
    }
    l.sort_by(|a, b| b.1.total_cmp(&a.1));
    l.truncate(10);
    let mut best: Option<([Vec3; 4], f32)> = None;
    let n = l.len();
    for a in 0..n { for b in a + 1..n { for c in b + 1..n { for d in c + 1..n {
        let mut q = [l[a].0, l[b].0, l[c].0, l[d].0];
        q.sort_by(|a, b| a.y.total_cmp(&b.y));
        if q[0].x < q[1].x { q.swap(0, 1) }
        if q[2].x < q[3].x { q.swap(2, 3) }
        let (wf, wh) = (q[0].x - q[1].x, q[2].x - q[3].x);
        let spread = (q[2].y + q[3].y - q[0].y - q[1].y) / 2.0;
        if wf < 0.03 * long || wh < 0.03 * long || spread < 0.15 * long { continue; }
        let uneven = ((q[0].y - q[1].y).abs() + (q[2].y - q[3].y).abs()) / spread;
        let aside = (q[0].x + q[1].x - q[2].x - q[3].x).abs() / (wf + wh);
        let other = (wf / wh).max(wh / wf) - 1.0;
        let sure = (1.0 - 0.35 * uneven - 0.4 * aside - 0.1 * other).min(1.0) * (spread / (0.35 * long)).min(1.0);
        if best.as_ref().is_none_or(|b| sure > b.1) { best = Some((q, sure)) }
    } } } }
    best.filter(|b| b.1 > 0.0)
}
/// Nose, neck (where it leaves the back) and root of the tail.
fn ends(f: &Flesh, feet: &[Vec3; 4], fore: f32, hind: f32, long: f32, equal: bool) -> [Option<Vec3>; 3] {
    let x = if equal { 0.0 } else { feet.iter().map(|q| q.x).sum::<f32>() / 4.0 };
    let above = vec3(x, (fore + hind) / 2.0, 2.0 * f.height);
    let Some(top) = f.bvh.ray(above, Vec3::NEG_Z, 3.0 * f.height).map(|h| h.position) else { return [None; 3] };
    let thick = f.bvh.ray(top - Vec3::Z * 1e-3 * f.height, Vec3::NEG_Z, f.height).map_or(0.2 * f.height, |h| h.distance).max(0.05 * f.height);
    // along the back, always just below the skin, until it rises to the neck or falls behind the rump
    let step = 0.02 * long;
    let walk = |sign: f32, end: f32| {
        let mut last = top;
        while (end - last.y) * sign > 0.0 {
            let from = vec3(x, last.y + sign * step, last.z - 0.3 * thick);
            let Some(h) = f.bvh.ray(from, Vec3::Z, 2.0 * f.height).filter(|h| h.normal.z > 0.0) else { break };
            if (h.position.z - last.z).abs() > 0.2 * thick + step { break; }
            last = h.position;
        }
        last
    };
    let neck = walk(-1.0, fore);
    let rump = walk(1.0, hind + 0.25 * (hind - fore));

    // the tail: the farthest end behind the hind legs that is no foot
    let reach = 0.015 * (long + f.height);
    let start = f.skin.nearest(top);
    let tip = f.skin.tips(&[start], 0.1 * long).into_iter().map(|t| t.0).find(|v| { let q = f.skin.at[*v as usize]; q.y > hind + 0.02 * long && feet.iter().all(|g| q.distance(*g) > 0.12 * long) && q.distance(rump) > 0.12 * long });
    let tail = tip.and_then(|tip| {
        let l = f.skin.follow(&[tip], reach, 3.0 * (long + f.height));
        // it ends where the ring around it suddenly runs around the whole rump
        let near = (0..l.at.len()).find(|i| l.at[*i].y < hind + 0.4 * (hind - fore))?;
        let k = l.base(near.max(4)).min(l.at.len() - 1);
        // a thick tail runs into the back without a step: then the end of the back is its root
        if l.at[..=k].iter().any(|q| q.y < hind - 0.2 * (hind - fore)) { return None; }
        Some(l.at[k]).filter(|q| q.distance(rump) < 0.6 * (hind - fore) + 0.2 * long)
    }).unwrap_or(rump);

    // the nose is the foremost place above the legs
    let low = top.z - thick;
    let first = f.skin.at.iter().filter(|q| q.z > low).map(|q| q.y).fold(f32::MAX, f32::min);
    let tip: Vec<Vec3> = f.skin.at.iter().filter(|q| q.z > low && q.y < first + 0.012 * long).copied().collect();
    let nose = (!tip.is_empty()).then(|| tip.iter().sum::<Vec3>() / tip.len() as f32).map(|q| if equal { q.with_x(0.0) } else { q });
    [nose.filter(|q| q.y < neck.y), Some(neck), Some(if equal { tail.with_x(0.0) } else { tail })]
}

impl Beast {
    fn get(&self, i: usize) -> Option<Vec3> {
        self.at[i].map(|p| p.at)
    }
    fn middle(&self, i: [usize; 2]) -> Option<Vec3> {
        Some((self.get(i[0])? + self.get(i[1])?) / 2.0)
    }
    /// The way the body looks: from the tail to the nose; straight ahead when it nearly is.
    pub fn face(&mut self) {
        let (Some(a), Some(b)) = (self.get(TAIL).or(self.middle([HIND[0][0], HIND[1][0]])), self.get(NOSE).or(self.get(NECK))) else { return };
        let Some(f) = (b - a).with_z(0.0).try_normalize() else { return };
        let turn = f.x.atan2(-f.y);
        let quarter = std::f32::consts::FRAC_PI_2;
        let near = (turn / quarter).round() * quarter;
        let turn = if (turn - near).abs() < 0.3 { near } else { turn };
        self.front = vec3(turn.sin(), -turn.cos(), 0.0);
    }
}

/// Everything about the shape, in the space of the skeleton: front -Y, left +X, ground z = 0.
pub(crate) struct Flesh {
    pub skin: Skin,
    pub bvh: MeshBvh,
    pub height: f32,
}
/// A slice through the body.
#[derive(Clone, Copy)]
pub(crate) struct Slice {
    pub center: Vec3,
    /// how far the surface is to the side and up from the middle
    pub side: f32,
    pub up: f32,
    /// mean radius
    pub radius: f32,
}
impl Flesh {
    /// Into the middle of the limb.
    pub fn center(&self, p: Vec3, along: Vec3, most: f32) -> Vec3 {
        let into = middle_of(&self.bvh, p, along, most).or_else(|| {
            let h = self.bvh.nearest(p, most)?;
            let q = self.bvh.ray(h.position - h.normal * self.height * 1e-4, -h.normal, most)?;
            middle_of(&self.bvh, h.position - h.normal * q.distance / 2.0, along, most)
        });
        match into {
            Some((c, _)) if c.distance(p) < most * 0.6 => c,
            _ => p,
        }
    }
    /// The slice across `along` at a point inside the body. Legs and other things that stick out of it hardly count.
    pub fn slice(&self, mut p: Vec3, along: Vec3) -> Slice {
        let along = along.normalize_or(Vec3::NEG_Y);
        let x = (Vec3::X - along * along.x).normalize_or(Vec3::X);
        let up = x.cross(along) * if x.cross(along).z < 0.0 { -1.0 } else { 1.0 };
        const N: usize = 24;
        let mut out = Slice { center: p, side: 0.0, up: 0.0, radius: 0.0 };
        for _ in 0..4 {
            let mut d: Vec<(Vec3, f32)> = (0..N).filter_map(|i| {
                let (s, c) = (i as f32 / N as f32 * std::f32::consts::TAU).sin_cos();
                let dir = x * c + up * s;
                self.bvh.ray(p, dir, self.height * 2.0).filter(|h| h.normal.dot(dir) > 0.0).map(|h| (dir, h.distance))
            }).collect();
            if d.len() < N / 2 {
                break;
            }
            let mut r: Vec<f32> = d.iter().map(|d| d.1).collect();
            r.sort_by(f32::total_cmp);
            let mid = r[r.len() / 2];
            d.iter_mut().for_each(|d| d.1 = d.1.min(1.6 * mid));
            let n = d.len() as f32;
            // the mean of opposite sides, not of all points: a gap in the ring must not pull
            let move_ = d.iter().map(|d| d.0 * d.1).sum::<Vec3>() * 2.0 / n;
            p += move_ * 0.6;
            let reach = |a: Vec3| { let l: Vec<f32> = d.iter().filter(|d| d.0.dot(a).abs() > 0.9).map(|d| d.1).collect(); l.iter().sum::<f32>() / l.len().max(1) as f32 };
            out = Slice { center: p, side: reach(x), up: reach(up), radius: mid };
        }
        out
    }
}

pub(crate) struct Maker {
    pub a: Armature,
}
impl Maker {
    /// The bone's X axis is the animal's left (for legs, spine and head alike), so a turn around X is a nod.
    pub fn bone(&mut self, name: &str, parent: &str, head: Vec3, tail: Vec3) {
        let mut b = Bone { parent: (!parent.is_empty()).then(|| parent.into()), head, tail, ..Default::default() };
        if head.distance(tail) < 1e-5 {
            b.tail = head + Vec3::Z * 1e-3;
        }
        let y = (b.tail - b.head).normalize();
        let x = (Vec3::X - y * y.x).try_normalize().unwrap_or(Vec3::NEG_Y);
        b.roll = b.roll_for_z(x.cross(y));
        b.use_connect = self.a.bones.get(parent).is_some_and(|p| p.tail.abs_diff_eq(head, 1e-5));
        self.a.bones.insert(name.into(), b);
    }
    /// Bones one after the other through the points.
    pub fn chain(&mut self, names: &[String], parent: &str, at: &[Vec3]) {
        let mut up = parent.to_string();
        for (n, w) in names.iter().zip(at.windows(2)) {
            self.bone(n, &up, w[0], w[1]);
            up = n.clone();
        }
    }
}
/// Skeleton for the animal. `known` = points that somebody gave; `at` is filled with what was used in the end.
///
/// The network calls the top of the free front leg "shoulder" and the wrist "elbow", the knee "hip" and the heel
/// "knee": that is where people mark them on an animal with fur. [`NAMES`] says what they are.
pub fn build(b: &mut Beast, whole: &Mesh, known: &[(usize, Vec3)]) -> Result<rig::Rig> {
    known.iter().for_each(|(i, p)| b.at[*i] = Some(Spot { at: *p, sure: 1.0 }));
    if b.halves.is_none() {
        b.face();
    }
    let bounds = whole.bounds();
    let height = bounds.size().z.max(1e-5);
    if let Some(i) = [NOSE, NECK, TAIL].iter().find(|i| b.at[**i].is_none()) {
        return Err(Error::invalid(format!("no place was found for: {0}. Give it in `points`: {{\"{0}\": [x, y, z]}}", NAMES[*i])));
    }
    let mut warnings: Vec<String> = vec![];
    let mut mid = (b.get(NECK).unwrap() + b.get(TAIL).unwrap()) / 2.0;
    if let Some(q) = b.halves {
        let side = vec3(-b.front.y, b.front.x, 0.0);
        mid -= side * (mid - q).dot(side);
    }
    let place = Affine3A::from_rotation_translation(Quat::from_rotation_z(b.front.x.atan2(-b.front.y)), mid.with_z(bounds.min.z));
    let to = place.inverse();
    let at: Vec<Vec3> = whole.positions.iter().map(|p| to.transform_point3(*p)).collect();
    let tris: Vec<[u32; 3]> = whole.triangulate().0.iter().map(|t| t.map(|c| whole.corner_verts[c as usize])).collect();
    let mesh = Mesh::from_polygons(at.clone(), &tris, &[])?;
    let mut p: Vec<Option<Vec3>> = b.at.iter().map(|s| s.map(|s| to.transform_point3(s.at))).collect();
    let sure: Vec<f32> = b.at.iter().map(|s| s.map_or(0.0, |s| s.sure)).collect();
    let given = |i: usize| known.iter().any(|k| k.0 == i);
    let flip = |v: Vec3| v * vec3(-1.0, 1.0, 1.0);
    let f = Flesh { skin: Skin::new(&at, &tris), bvh: MeshBvh::new(&mesh), height };
    if b.halves.is_some() {
        // equal halves: what differs between left and right are mistakes, unless the legs stand differently
        let near = 0.12 * (p[NECK].unwrap() - p[TAIL].unwrap()).length().max(0.15 * height);
        for i in 0..p.len() {
            let j = mirrored(i);
            if given(i) || given(j) { continue; }
            if i == j {
                if i != TIP { p[i] = p[i].map(|q| q.with_x(0.0)); }
            } else if let (true, Some(l), Some(r)) = (i < j, p[i], p[j]) {
                let (a, c) = (sure[i].max(0.05), sure[j].max(0.05));
                let even = (l * a + flip(r) * c) / (a + c);
                if l.distance(flip(r)) < near { (p[i], p[j]) = (Some(even), Some(flip(even))); }
            }
        }
    }

    // ---- the middle: from the root of the tail to the neck
    let (rump, nape) = (p[TAIL].unwrap(), p[NECK].unwrap());
    let long = rump.distance(nape).max(0.15 * height);
    let axis = (nape - rump).normalize_or(Vec3::NEG_Y);
    let spine = |k: f32| {
        // the marks lie on the back: go below it before looking for the middle
        let q = rump.lerp(nape, k);
        let inside = f.bvh.contains(q);
        let q = if inside { q } else { f.bvh.nearest(q, height).map_or(q, |h| h.position - h.normal * 0.06 * long) };
        let s = f.slice(q + Vec3::NEG_Z * 0.02 * long, axis);
        (s, s.center + (Vec3::Z - axis * axis.z).normalize_or(Vec3::Z) * s.up * 0.3)
    };
    let (eyes, nose) = (p[0].zip(p[1]).map(|(a, b)| (a + b) / 2.0), p[NOSE].unwrap());
    let face = eyes.unwrap_or(nose + vec3(0.0, 0.2 * long, 0.1 * long));
    let muzzle = face.distance(nose).max(0.08 * long);
    // the middle of the skull lies half way between the eyes and the back of the head
    let back = ((face - nose).with_x(0.0).with_z(0.0).normalize_or(Vec3::Y) + Vec3::Y).normalize();
    let deep = f.bvh.ray(face + back * 0.3 * muzzle, back, 1.5 * long).filter(|h| h.normal.dot(back) > 0.0).map_or(1.6 * muzzle, |h| h.distance);
    let brain = face + back * (0.3 * muzzle + deep * 0.45);
    // the spine runs along the back, everywhere equally deep under it: thighs and belly must not pull it down
    let up = (Vec3::Z - axis * axis.z).normalize_or(Vec3::Z);
    let cuts = [0.14, 0.38, 0.62, 0.82].map(|k| spine(k).0);
    let mut thick = cuts.map(|c| c.up);
    thick.sort_by(f32::total_cmp);
    let thick = (thick[1] + thick[2]) / 2.0;
    // the marks lie on the back, so nothing much above their line is back: there the neck and the head begin
    let joint = |c: Slice| {
        let k = ((c.center - rump).dot(axis) / long).clamp(0.0, 1.0);
        let line = (rump.lerp(nape, k) - c.center).dot(up);
        let top = f.bvh.ray(c.center, up, 3.0 * thick.max(c.up)).map_or(c.up, |h| h.distance).min((line + 0.08 * long).max(0.3 * thick));
        c.center + up * (top - 0.7 * thick)
    };
    let [hips, mut loin, mut ribs, mut chest] = cuts.map(joint);
    // seen from above the back is a straight line, also when the head looks aside
    let (tail_end, neck_end) = ((hips + loin) / 2.0, (ribs + chest) / 2.0);
    let slope = (neck_end.x - tail_end.x) / (neck_end.y - tail_end.y).min(-1e-3 * long);
    let hips = hips.with_x(tail_end.x + (hips.y - tail_end.y) * slope);
    [&mut loin, &mut ribs, &mut chest].into_iter().for_each(|q| q.x = tail_end.x + (q.y - tail_end.y) * slope);
    let (pelvis, trunk) = (cuts[0], cuts[3]);
    let throat = spine(1.0).1;
    // the head turns where the neck is thinnest
    let skull = (0..=17).map(|i| throat.lerp(brain, i as f32 / 20.0)).map(|q| (f.slice(q, brain - throat).radius * (1.0 + 0.15 * q.distance(brain) / throat.distance(brain).max(1e-6)), q)).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(brain, |q| q.1);
    let base = if skull.distance(throat) > 0.25 * long { throat } else { chest.lerp(skull, 0.45) };

    // ---- feet: where the model touches the ground, two in front and two behind
    let soles: Vec<Vec<u32>> = f.skin.groups(|q| q.z < 0.04 * height).into_iter().filter(|g| g.len() > 2).collect();
    let middle = |g: &[u32]| Aabb::from_points(&g.iter().map(|v| f.skin.at[*v as usize]).collect::<Vec<_>>()).center().with_z(0.0);
    let mut feet: Vec<(Vec<u32>, Vec3)> = vec![];
    for (k, i) in [FRONT[0][2], FRONT[1][2], HIND[0][2], HIND[1][2]].into_iter().enumerate() {
        let side = [1.0, -1.0][k % 2];
        let paw = p[i].filter(|_| given(i) || sure[i] > 0.25);
        // where this foot should be when the network does not know
        let guess = if k < 2 { chest } else { hips }.with_z(0.0) + Vec3::X * side * trunk.side * 0.7;
        let cost = |g: &Vec<u32>| {
            let c = middle(g);
            let wrong_side = c.x * side < -0.03 * long;
            let taken = feet.iter().any(|f| f.1.distance(c) < 1e-6);
            let far = c.distance(guess) / long + paw.map_or(0.0, |p| c.distance(p.with_z(0.0)) / long * sure[i].min(0.8));
            if wrong_side || taken { f32::INFINITY } else { far }
        };
        let best = soles.iter().map(|g| (cost(g), g)).min_by(|a, b| a.0.total_cmp(&b.0)).filter(|b| b.0 < 1.1 && !given(i));
        let (own, at) = match (best, paw) {
            (Some((_, g)), _) => (g.clone(), middle(g)),
            (_, Some(p)) => (vec![f.skin.nearest(p)], p.with_z(0.0)),
            _ => {
                warnings.push(format!("the {} was guessed; correct it in `points`", NAMES[i]));
                (vec![f.skin.nearest(guess)], guess)
            }
        };
        p[i] = Some(at);
        feet.push((own, at));
    }
    let ends = |own: &[u32]| own.iter().map(|v| f.skin.at[*v as usize].y).fold((f32::INFINITY, f32::NEG_INFINITY), |a, y| (a.0.min(y), a.1.max(y)));

    // the middle plane, when both sides are nearly the same
    let same = b.halves.is_some() || [rump, nape, nose].iter().all(|q| (q.x - feet.iter().map(|f| f.1.x).sum::<f32>() / 4.0).abs() < 0.1 * long);
    let flat = |q: Vec3| if same { q.with_x(0.0) } else { q };
    let mut m = Maker { a: Armature::default() };
    m.bone("root", "", Vec3::ZERO, Vec3::Z * 0.1 * height);
    m.a.bones[0].use_deform = false;
    m.chain(&["hips", "spine", "spine1", "chest"].map(String::from), "root", &[hips, loin, ribs, chest, base].map(flat));
    let neck = base.distance(skull);
    let n = if neck > 0.9 * long { 3 } else if neck > 0.4 * long { 2 } else { 1 };
    let names: Vec<String> = (0..n).map(|i| if i == 0 { "neck".into() } else { format!("neck{i}") }).collect();
    let at: Vec<Vec3> = (0..=n).map(|i| flat(base.lerp(skull, i as f32 / n as f32))).collect();
    m.chain(&names, "chest", &at);
    m.bone("head", names.last().unwrap(), flat(skull), flat(nose.lerp(brain, 0.15)));

    // ---- what sticks out: ears and tail
    let start = f.skin.nearest(ribs + Vec3::Z * trunk.up);
    let tips = f.skin.tips(&[start], 0.12 * long.max(height * 0.5));
    let step = (0.01 * (long + height)).max(1e-6);
    let place_of = |v: u32| f.skin.at[v as usize];
    let mut ears: [Option<(Vec3, Vec3)>; 2] = [None, None];
    for s in 0..2 {
        let sign = [1.0, -1.0][s];
        let tip = if given(EAR[s]) { p[EAR[s]].map(|q| f.skin.nearest(q)) } else {
            tips.iter().map(|t| t.0).filter(|v| { let q = place_of(*v); q.x * sign > 0.0 && q.z > face.z && (q.y - brain.y).abs() < 1.3 * deep && q.distance(brain) < 3.0 * deep && q.distance(brain) > 0.35 * deep }).max_by(|a, b| place_of(*a).distance(brain).total_cmp(&place_of(*b).distance(brain)))
        };
        // short or round ears are no tips of their own: the highest place on this side of the skull
        let tip = tip.or_else(|| (0..f.skin.at.len() as u32).filter(|v| { let q = place_of(*v); q.x * sign > 0.1 * deep && (q.y - brain.y).abs() < 0.9 * deep && q.z - brain.z > 0.55 * deep && q.distance(brain) < 2.5 * deep }).max_by(|a, b| place_of(*a).z.total_cmp(&place_of(*b).z)));
        let Some(tip) = tip else { continue };
        // an ear is what stands out of the round skull
        let way = place_of(tip) - brain;
        let round = f.slice(brain, way).radius.clamp(0.25 * deep, 0.9 * deep);
        let root = brain + way * (0.95 * round / way.length().max(1e-6)).min(1.0);
        if place_of(tip).distance(root) > 0.15 * deep {
            ears[s] = Some((root, place_of(tip)));
        }
    }
    if let (true, [Some(l), Some(r)]) = (same, ears) {
        if (l.1 - flip(r.1)).length() < 0.2 * long {
            let (a, c) = ((l.0 + flip(r.0)) / 2.0, (l.1 + flip(r.1)) / 2.0);
            ears = [Some((a, c)), Some((flip(a), flip(c)))];
        }
    }
    for s in 0..2 {
        if let Some((a, c)) = ears[s] {
            m.bone(&format!("ear.{}", ["L", "R"][s]), "head", a, c);
            p[EAR[s]] = Some(c);
        }
    }
    let tip = if given(TIP) { p[TIP].map(|q| f.skin.nearest(q)) } else {
        tips.iter().map(|t| t.0).filter(|v| { let q = place_of(*v); q.y > hips.y && !feet.iter().any(|g| g.0.contains(v) || q.distance(g.1) < 0.2 * long) }).max_by(|a, b| place_of(*a).distance(rump).total_cmp(&place_of(*b).distance(rump)))
    };
    let mut tail = 0;
    if let Some(tip) = tip.filter(|v| place_of(*v).distance(rump) > 0.15 * long) {
        let l = f.skin.follow(&[tip], step, 3.0 * (long + height));
        let near = l.nearest(rump);
        // the thinnest ring at the root of the tail
        let k = (near.saturating_sub(5)..(near + 4).min(l.at.len())).min_by(|a, b| l.girth[*a].total_cmp(&l.girth[*b])).unwrap_or(near);
        // a thick tail that curls has no clear rings near its root: go straight to the mark there
        let root = f.center(rump, l.at[k] - rump, 0.3 * long);
        let mut l = Line { at: l.at[..=k].to_vec(), girth: l.girth[..=k].to_vec(), step };
        if l.at[k].distance(root) > 0.1 * long {
            while l.at.len() > 3 && l.at[l.at.len() - 1].distance(root) > l.at[l.at.len() - 2].distance(root) { l.at.pop(); }
            l.at.push(root);
            l.girth.push(0.0);
        }
        let k = l.at.len() - 1;
        let length = l.along()[k];
        tail = ((length / (0.22 * long)).round() as usize).clamp(2, 6);
        let mut at: Vec<Vec3> = (0..=tail).map(|i| l.point(k + 1, 1.0 - i as f32 / tail as f32)).collect();
        if same && at.iter().all(|q| q.x.abs() < 0.12 * long) {
            at.iter_mut().for_each(|q| q.x = 0.0);
        }
        p[TIP] = Some(place_of(tip));
        p[TAIL] = Some(at[0]);
        let names: Vec<String> = (0..tail).map(|i| if i == 0 { "tail".into() } else { format!("tail{i}") }).collect();
        m.chain(&names, "hips", &at);
    }
    if tail == 0 {
        warnings.push("no tail was found; if there is one, give \"tail\" (its root) and \"tailTip\" in `points`".into());
    }

    // ---- legs
    for s in 0..2 {
        let n = |b: &str| format!("{b}.{}", ["L", "R"][s]);
        let side = [1.0, -1.0][s];
        // a mark counts when it is above its own foot
        let mark = |i: usize, sole: Vec3, reach: f32, z: std::ops::Range<f32>| p[i].filter(|q| given(i) || sure[i] > 0.4 && q.with_z(0.0).distance(sole) < reach && z.contains(&q.z) && q.x * side > -0.02 * long);

        // front: up the leg to where it joins the chest
        let [top, bow, paw] = FRONT[s];
        let (own, sole) = feet[s].clone();
        let l = f.skin.follow(&own, step, chest.z + 0.3 * long);
        let free = l.at[l.base(4)];
        let limit = chest.z * 0.85;
        let elbow = mark(top, sole, 0.35 * chest.z.max(0.4 * long), 0.35 * chest.z..chest.z).unwrap_or_else(|| {
            let z = free.z.clamp(0.4 * chest.z, limit);
            (if free.with_z(0.0).distance(sole) < 0.3 * long { free } else { sole }).with_z(z)
        });
        let elbow = if given(top) { elbow } else { f.center(elbow, Vec3::Z, 0.3 * chest.z) };
        let wrist = mark(bow, sole, 0.35 * chest.z.max(0.4 * long), 0.12 * elbow.z..0.8 * elbow.z).unwrap_or_else(|| sole.lerp(elbow, 0.42).with_z(0.42 * elbow.z));
        let wrist = if given(bow) { wrist } else { f.center(wrist, elbow - sole, 0.25 * chest.z) };
        let rise = (chest.z - elbow.z).max(0.15 * chest.z);
        let shoulder = vec3(elbow.x * 0.92, elbow.y - 0.35 * rise, elbow.z + 0.62 * rise);
        let elbow = bent(shoulder, elbow, wrist, Vec3::Y, 0.03);
        let blade = vec3(shoulder.x * 0.65, elbow.y.lerp(chest.y, 0.5) + 0.1 * rise, elbow.z + 1.15 * rise);
        let (toe, _) = ends(&own);
        let toe = toe.min(sole.y - 0.04 * chest.z);
        let ball = vec3(sole.x, sole.y.lerp(toe, 0.3), 0.2 * wrist.z);
        m.bone(&n("shoulder"), "chest", blade, shoulder);
        m.bone(&n("upperarm"), &n("shoulder"), shoulder, elbow);
        m.bone(&n("forearm"), &n("upperarm"), elbow, wrist);
        m.bone(&n("hand"), &n("forearm"), wrist, ball);
        m.bone(&n("fingers"), &n("hand"), ball, vec3(ball.x, toe, ball.z * 0.6));

        // behind: the hip lies in the pelvis, the knee in front of it, the heel sticks out to the back
        let [upper, hock, paw_] = HIND[s];
        let (own, sole) = feet[2 + s].clone();
        let hip = vec3(side * pelvis.side * 0.55, hips.y.lerp(sole.y, 0.15), hips.z - 0.3 * pelvis.up);
        let hip = if same { hip } else { hip + Vec3::X * hips.x };
        let (toe, end) = ends(&own);
        let resting = end - toe > 0.45 * hip.z;
        let knee = mark(upper, sole, 0.9 * hip.z, 0.3 * hip.z..0.95 * hip.z).filter(|q| q.y < hip.y + 0.1 * hip.z).unwrap_or_else(|| vec3(sole.x.lerp(hip.x, 0.4), hip.y.min(sole.y) - 0.18 * hip.z, 0.55 * hip.z));
        let knee = if given(upper) { knee } else { f.center(knee, sole - hip, 0.3 * hip.z) };
        let heel = if resting {
            // the whole foot lies on the ground
            vec3(sole.x, end - 0.12 * (end - toe), 0.12 * hip.z)
        } else {
            mark(hock, sole, 0.6 * hip.z, 0.12 * hip.z..0.8 * knee.z).filter(|q| given(hock) || q.y > sole.y.min(knee.y)).unwrap_or_else(|| heel(&f, &own, knee, sole))
        };
        let knee = bent(hip, knee, heel, Vec3::NEG_Y, 0.03);
        let toe = toe.min(sole.y - 0.04 * hip.z);
        let ball = if resting { vec3(sole.x, toe + 0.3 * (end - toe), 0.05 * hip.z) } else { vec3(sole.x, sole.y.lerp(toe, 0.3), (0.2 * heel.z).min(0.06 * height)) };
        m.bone(&n("thigh"), "hips", hip, knee);
        m.bone(&n("shin"), &n("thigh"), knee, heel);
        m.bone(&n("foot"), &n("shin"), heel, ball);
        m.bone(&n("toes"), &n("foot"), ball, vec3(ball.x, toe, ball.z * 0.6));
        for (i, q) in [(top, elbow), (bow, wrist), (paw, feet[s].1), (upper, knee), (hock, heel), (paw_, sole)] {
            p[i] = Some(q);
        }
    }
    for (i, q) in p.iter().enumerate() {
        b.at[i] = q.map(|q| Spot { at: place.transform_point3(q), sure: b.at[i].map_or(0.5, |s| s.sure) });
    }
    Ok(rig::Rig { armature: m.a, place, height, fingers: [false; 2], warnings })
}

/// The heel: the hindmost place of the lower leg, between knee and paw.
fn heel(f: &Flesh, own: &[u32], knee: Vec3, sole: Vec3) -> Vec3 {
    let lower = knee.distance(sole).max(1e-4);
    let d = f.skin.walk(own);
    let line = |z: f32| sole.lerp(knee, ((z - sole.z) / (knee.z - sole.z).max(1e-4)).clamp(0.0, 1.0));
    let guess = line(0.45 * knee.z) + Vec3::Y * 0.16 * lower;
    let far = |q: Vec3| q.y - line(q.z).y;
    let best = (0..f.skin.at.len()).filter(|v| {
        let q = f.skin.at[*v];
        d[*v] < 1.1 * lower && (0.12 * knee.z..0.72 * knee.z).contains(&q.z) && (q.x - line(q.z).x).abs() < 0.2 * lower && far(q) < 0.6 * lower
    }).max_by(|a, b| far(f.skin.at[*a]).total_cmp(&far(f.skin.at[*b])));
    let Some(q) = best.map(|v| f.skin.at[v]).filter(|q| far(*q) > 0.08 * lower) else { return f.center(guess, sole - knee, 0.3 * lower) };
    // from the skin into the middle of the joint
    let thick = f.bvh.ray(q + Vec3::NEG_Y * f.height * 1e-3, Vec3::NEG_Y, lower).map_or(0.1 * lower, |h| h.distance).min(0.35 * lower);
    let inside = q + Vec3::NEG_Y * thick * 0.45;
    inside.with_x(line(inside.z).x * 0.5 + inside.x * 0.5)
}
