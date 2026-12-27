//! `asset.drape`: an apron, a coat or a skirt that is one piece with the model hangs from the belt and lies on the legs.
//!
//! The cloth is found by its outline: seen from outside towards the axis between the hips it covers the gap between the
//! legs, and it ends in a ledge. Up to six columns carry it (front, side and back of each leg). A column is a bone from
//! the belt to a point of the cloth on the thigh; that point goes with the thigh but never further in than at rest.

use crate::*;
use genga_core::*;
use genga_geo::bvh::MeshBvh;
use rayon::prelude::*;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::f32::consts::{PI, TAU};

pub(crate) fn register(r: &mut Registry) {
    r.op("asset.drape", drape);
}

/// How much of a short column is the upper piece.
const UPPER: f32 = 0.55;
/// Directions around the figure: 0 = front, a quarter = its left side.
const AROUND: usize = 72;
const FRAME: &str = "ClothHips";
/// How far the body leans, in radians, until the cloth no longer hangs straight down.
const HANG: f32 = 0.55;

/// Where the figure stands, in the space of its skeleton (Z up).
struct Stand {
    hip: Vec3,
    left: Vec3,
    front: Vec3,
    /// half the distance of the hip joints
    half: f32,
    knee: f32,
    foot: f32,
    /// the soles
    floor: f32,
    height: f32,
}
impl Stand {
    fn dir(&self, turn: f32) -> Vec3 {
        self.front * turn.cos() + self.left * turn.sin()
    }
    /// direction (-PI..PI), distance from the axis
    fn polar(&self, p: Vec3) -> (f32, f32) {
        let d = (p - self.hip).with_z(0.0);
        (d.dot(self.left).atan2(d.dot(self.front)), d.length())
    }
    fn outer(&self, b: &MeshBvh, turn: f32, z: f32) -> Option<f32> {
        let d = self.dir(turn);
        b.ray(self.hip.with_z(z) + d * self.height, -d, self.height).map(|h| self.height - h.distance)
    }
    /// The surface straight before (or behind) one leg.
    fn before(&self, b: &MeshBvh, side: f32, out: Vec3, z: f32) -> Option<Vec3> {
        b.ray(self.hip.with_z(z) + self.left * side * self.half + out * self.height, -out, self.height).map(|h| h.position)
    }
}
fn turn(i: usize) -> f32 {
    let a = i as f32 / AROUND as f32 * TAU;
    if a > PI { a - TAU } else { a }
}

/// Height of the lower edge of the cloth in each direction; `None` = no cloth there.
fn hems(s: &Stand, b: &MeshBvh) -> Vec<Option<f32>> {
    let step = s.height * 0.004;
    let thigh = s.hip.z - s.knee;
    let top = s.hip.z - 0.1 * thigh;
    let rows = ((top - s.floor - 0.015 * s.height) / step).max(4.0) as usize;
    let z = |k: usize| top - k as f32 * step;
    let r: Vec<Vec<f32>> = (0..AROUND).into_par_iter().map(|i| (0..rows).map(|k| s.outer(b, turn(i), z(k)).unwrap_or(0.0)).collect()).collect();
    let mut hem = vec![None; AROUND];
    let mut ends = vec![];
    let mut queue = std::collections::VecDeque::new();
    // in the middle the cloth hides the gap between the legs
    for i in [0, AROUND / 2] {
        let k = r[i].iter().position(|v| *v < 0.6 * r[i][0]).unwrap_or(rows);
        if r[i][0] > 0.0 && k > 0 && z(k - 1) < s.hip.z - 0.45 * thigh {
            hem[i] = Some(z(k - 1));
            ends.push(z(k - 1));
            queue.extend([(i, 1, z(k - 1), 0), (i, AROUND - 1, z(k - 1), 0)]);
        }
    }
    // cuffs and folds of the trousers lie lower
    let lowest = ends.iter().fold(f32::MAX, |a, b| a.min(*b)) - 0.03 * s.height;
    // from there the edge goes on to both sides as long as there is a ledge at about the same height
    while let Some((from, by, last, missed)) = queue.pop_front() {
        let i = (from + by) % AROUND;
        if hem[i].is_some() {
            continue;
        }
        let near = (2..rows - 2).filter(|k| (z(*k) - last).abs() < 0.008 * s.height * (missed + 2) as f32 && z(*k) > lowest);
        let ledge = near.map(|k| (r[i][k - 2] - r[i][k + 2], k)).filter(|d| d.0 > 0.01 * s.height);
        // folds of the trousers are ledges as well: the nearer one counts more
        let score = |d: &(f32, usize)| d.0 - 0.4 * (z(d.1) - last).abs();
        let found = ledge.max_by(|a, b| score(a).total_cmp(&score(b))).map(|d| z(d.1)).or_else(|| {
            // before a shoe a robe has no ledge
            let above = (((top - last) / step) as usize).saturating_sub(3);
            (last < s.foot + 0.03 * s.height && r[i][above] > 0.75 * r[i][0]).then_some(last)
        });
        match found {
            Some(h) => {
                hem[i] = Some(h);
                // what was jumped over lies between two found places
                for m in 1..=missed {
                    hem[(i + (AROUND - by) * m) % AROUND] = Some(lerp(h, last, m as f32 / (missed + 1) as f32));
                }
                queue.push_back((i, by, h, 0));
            }
            None if missed < 5 => queue.push_back((i, by, last, missed + 1)),
            None => {}
        }
    }
    hem
}

/// One of the columns.
struct Column {
    name: &'static str,
    /// 1 left, -1 right, 0 between the legs
    side: f32,
    /// 0 front, 1 side, 2 back
    place: usize,
    /// at the belt, on the thigh
    top: Vec3,
    low: Vec3,
    /// height of the lower edge
    hem: f32,
    /// the cloth goes on below `low`
    more: bool,
    /// short cloth in front: the knee before it. Such a column keeps its length in two pieces, and over a lifted leg the
    /// lower one hangs down
    knee: Option<Vec3>,
    /// it is narrower than the legs are apart: a lifted knee passes beside it
    flap: bool,
    /// long cloth: down to here before the shin
    shin: Option<Vec3>,
    /// the skin of the leg behind `low` and `shin`: cloth that stands away from the leg waits until it is reached
    skin: [Vec3; 2],
}
const COLUMNS: [(&str, f32, usize); 8] = [("ClothFrontLeft", 1.0, 0), ("ClothFrontRight", -1.0, 0), ("ClothLeft", 1.0, 1), ("ClothRight", -1.0, 1), ("ClothBackLeft", 1.0, 2), ("ClothBackRight", -1.0, 2), ("ClothFront", 0.0, 0), ("ClothBack", 0.0, 2)];

/// Let an apron, a coat, a robe or a skirt that is one piece with the model hang from the belt instead of bending with the legs.
///
/// After asset.rig, before or after asset.move. The cloth is found by itself: it hides the gap between the legs in front or behind and ends in an edge. It gets bones under Hips that follow the thighs by constraints: a lifted leg pushes the cloth, a leg that goes away leaves it hanging. No simulation; asset.export writes it into every move. Trousers, short jackets and bare legs stay as they are: `changed` is false then, with the reason in `why`. The answer gives the height of the edges in metres and the bones.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DrapeP {
    /// the mesh of the figure; default: the active object
    object: Option<String>,
    /// height in metres where the cloth is held, for example the belt; default: a little above the hip joints
    from: Option<f32>,
}
fn drape(s: &mut Session, p: DrapeP) -> Result<Value> {
    let name = s.target(p.object.as_deref())?;
    let mesh = s.doc.mesh_of(&name)?.clone();
    let rig = s.doc.object(&name)?.modifiers.iter().find_map(|x| match &x.kind { ModifierKind::Armature { object, .. } => object.clone(), _ => None });
    let rig = rig.ok_or_else(|| Error::invalid(format!("\"{name}\" has no skeleton yet; call asset.rig first")))?;
    let ObjectData::Armature(data) = s.doc.object(&rig)?.data.clone() else { return Err(Error::invalid(format!("\"{rig}\" is no skeleton"))) };
    let place = s.matrix_world(&rig)?;
    let to_rig = place.inverse() * s.matrix_world(&name)?;
    let arm = s.doc.armatures[&data].clone();
    if arm.bones.contains_key(FRAME) {
        return Err(Error::invalid(format!("the cloth of \"{name}\" hangs already; to do it again, load the state after asset.rig")));
    }
    let bone = |n: &str| arm.bones.get(n).map(|b| b.head).ok_or_else(|| Error::invalid(format!("the skeleton has no bone \"{n}\"; this needs a person or a creature on two legs with the skeleton of asset.rig")));
    bone("Hips")?;
    let (l, r) = (bone("LeftUpperLeg")?, bone("RightUpperLeg")?);
    let at: Vec<Vec3> = mesh.positions.iter().map(|q| to_rig.transform_point3(*q)).collect();
    let size = Aabb::from_points(&at);
    let left = (l - r).with_z(0.0).normalize_or(Vec3::X);
    let st = Stand {
        hip: (l + r) * 0.5,
        left,
        front: left.cross(Vec3::Z),
        half: (l - r).with_z(0.0).length() * 0.5,
        knee: (bone("LeftLowerLeg")?.z + bone("RightLowerLeg")?.z) * 0.5,
        foot: (bone("LeftFoot")?.z + bone("RightFoot")?.z) * 0.5,
        floor: size.min.z,
        height: size.size().z,
    };
    let no = |why: &str| Ok(json!({ "object": name, "changed": false, "why": why }));
    if st.half < 0.01 * st.height || st.hip.z - st.knee < 0.05 * st.height || st.knee <= st.foot {
        return no("the legs of the skeleton do not hang straight down, so cloth over them cannot be found");
    }

    // arms, hands and what falls from the head are no cloth of the legs
    let away: Vec<bool> = mesh.vertex_groups.iter().map(|g| ["Arm", "Hand", "Shoulder", "Thumb", "Index", "Middle", "Ring", "Little", "Head", "Neck", "Hair"].iter().any(|k| g.contains(k))).collect();
    let far = |v: usize| mesh.deform.of(v).iter().filter(|w| away[w.group as usize]).map(|w| w.weight).sum::<f32>() > 0.3;
    let far: Vec<bool> = (0..mesh.vert_count()).map(far).collect();
    let faces: Vec<Vec<u32>> = mesh.faces().filter(|f| !f.iter().any(|v| far[*v as usize])).map(|f| f.to_vec()).collect();
    let body = MeshBvh::new(&Mesh::from_polygons(at.clone(), &faces, &[])?);
    let hem = hems(&st, &body);
    let covered = hem.iter().flatten().count();
    if covered < AROUND / 9 {
        return no("nothing hangs over the legs: there is no apron, coat or skirt that hides the gap between them");
    }
    let hem_at = |a: f32| -> Option<f32> {
        let x = a.rem_euclid(TAU) / TAU * AROUND as f32;
        let (i, f) = (x as usize % AROUND, x.fract());
        match (hem[i], hem[(i + 1) % AROUND]) {
            (Some(a), Some(b)) => Some(lerp(a, b, f)),
            (a, b) => if f < 0.5 { a } else { b },
        }
    };
    // 1 on the cloth, going to 0 at its edges at the sides
    let own: Vec<f32> = (0..AROUND).map(|i| { let gap = (0..4).find(|k| hem[(i + k) % AROUND].is_none() || hem[(i + AROUND - k) % AROUND].is_none()); gap.map_or(1.0, |k| k as f32 / 3.0) }).collect();
    let own_at = |a: f32| { let x = a.rem_euclid(TAU) / TAU * AROUND as f32; lerp(own[x as usize % AROUND], own[(x as usize + 1) % AROUND], x.fract()) };

    let belt = p.from.map_or(st.hip.z + 0.045 * st.height, |z| place.inverse().transform_point3(vec3(0.0, 0.0, z)).z);
    if !(st.knee..size.max.z).contains(&belt) {
        return Err(Error::invalid(format!("\"from\" is {:.2} m, but the cloth has to be held above the knees and below the top of the head", p.from.unwrap_or(0.0))));
    }
    // where the front and the back of a thigh lie
    let crest = |out: Vec3, side: f32| st.before(&body, side, out, lerp(st.hip.z, st.knee, 0.4)).map_or(out.dot(st.front).signum().acos(), |p| st.polar(p).0.abs());
    let edge = [0.0, 1.0, 2.0].map(|k| if k == 0.0 { (crest(st.front, 1.0) + crest(st.front, -1.0)) * 0.5 } else if k == 1.0 { PI * 0.5 } else { (crest(-st.front, 1.0) + crest(-st.front, -1.0)) * 0.5 });
    let skin = |side: f32, out: Vec3, cloth: Vec3| -> Result<Vec3> {
        let leg = if side > 0.0 { "Left" } else { "Right" };
        let (a, b) = (bone(&format!("{leg}LowerLeg"))?, bone(&format!("{leg}Foot"))?);
        let c = a.lerp(b, ((a.z - cloth.z) / (a.z - b.z).max(1e-6)).clamp(0.0, 1.0)).with_z(cloth.z);
        let far = (cloth - c).dot(out).max(0.0);
        // a leg that nobody can see may be missing
        let r = body.ray(c, out, far).filter(|h| h.normal.dot(out) > 0.0 && h.distance > 0.01 * st.height).map_or(0.05 * st.height, |h| h.distance);
        Ok(c + out * (r + 0.012 * st.height).min(far))
    };
    // a hard part of the thigh under the cloth, like a wide trouser leg, does not bend at the knee: how far down it goes
    let hard: Vec<bool> = mesh.vertex_groups.iter().map(|g| g.starts_with("stiff.")).collect();
    let thigh = ["LeftUpperLeg", "RightUpperLeg"].map(|n| mesh.vertex_groups.iter().position(|g| g == n));
    let mut under = st.knee - 0.025 * st.height;
    for (v, p) in at.iter().enumerate().filter(|(_, p)| p.z < st.knee) {
        let w = mesh.deform.of(v);
        if w.iter().any(|w| hard[w.group as usize] && w.weight > 0.5) && w.iter().any(|w| thigh.contains(&Some(w.group as usize)) && w.weight > 0.5) {
            let (a, r) = st.polar(*p);
            if hem_at(a).is_some_and(|h| p.z > h) && st.outer(&body, a, p.z).is_some_and(|o| o > r + 0.012 * st.height) { under = under.min(p.z - 0.01 * st.height) }
        }
    }
    // how far the cloth in front goes to the side
    let wide = [1, AROUND - 1].iter().flat_map(|by| (0..AROUND / 4).map(move |k| k * by % AROUND).map_while(|i| Some((i, hem[i]?)))).filter_map(|(i, h)| Some(st.outer(&body, turn(i), h + 0.02 * st.height)? * turn(i).sin().abs())).fold(0.0, f32::max);
    let mut columns: Vec<Column> = vec![];
    for (name, side, k) in COLUMNS {
        let Some(h) = hem_at(if side == 0.0 { k as f32 * PI * 0.5 } else { edge[k] * side }) else { continue };
        // a little below the knee, so that a bent knee stays under it
        let low = h.max(if k == 0 { under } else { st.knee - 0.025 * st.height }) + 0.004 * st.height;
        if low > lerp(belt, st.knee, 0.35) {
            continue;
        }
        let out = [st.front, st.left * side, -st.front][k];
        let find = |z: f32| if k == 1 { st.outer(&body, PI * 0.5 * side, z).map(|r| st.hip.with_z(z) + out * r) } else { st.before(&body, side, out, z) };
        let (Some(a), Some(b)) = (find(belt), find(low)) else { continue };
        let long = h < lerp(st.knee, st.foot, 0.35);
        // under long cloth a leg swings to the middle; short cloth is held well enough by both sides
        if side == 0.0 && !(long && columns.iter().filter(|c| c.place == k && c.shin.is_some()).count() == 2) {
            continue;
        }
        // behind, the heel pushes
        let end = if k == 2 { st.floor + 0.01 * st.height } else { h.max(st.foot) };
        let more = h < low - 0.02 * st.height;
        let knee = if more || k != 0 { None } else { find(st.knee).map(|p| p + out * 0.018 * st.height) };
        let shin = if long && k != 1 { find(h.max(st.foot)).map(|p| p.with_z(end)) } else { None };
        let skin = if side == 0.0 { [b; 2] } else { [skin(side, out, b)?, skin(side, out, shin.unwrap_or(b))?] };
        columns.push(Column { name, side, place: k, top: a, low: b, hem: h, more, knee, flap: wide < st.half, shin, skin });
    }
    // a narrow flap between the legs reaches at most one of them by chance: it hangs from the hips
    let both = [0, 1, 2].map(|k| k == 1 || columns.iter().filter(|c| c.place == k && c.side != 0.0).count() == 2);
    columns.retain(|c| both[c.place]);
    if columns.iter().all(|c| c.place == 1) {
        return no("the cloth ends too high above the knees to hang over the legs");
    }

    let (new, moved) = weigh(&st, &mesh, &at, &far, (&body, &faces), &columns, edge, belt, &hem_at, &own_at);
    let bones = install(s, &st, &rig, &data, &columns, &lying(&st, &new, &at, &columns))?;
    *s.doc.mesh_of_mut(&name)? = new;
    let world = |z: f32| super::num(place.transform_point3(st.hip.with_z(z)).z);
    let around = |k: usize| hem[k].map(world);
    Ok(json!({
        "object": name, "armature": rig, "changed": true, "bones": bones, "vertices": moved, "from": world(belt),
        "edge": { "front": around(0), "left": around(AROUND / 4), "back": around(AROUND / 2), "right": around(AROUND / 4 * 3) },
        "covers": super::num(covered as f32 / AROUND as f32),
    }))
}

/// How high above the ground the ends of the two pieces of each column have to stay, as shares of the height: on somebody
/// who lies on it the cloth must not be in the ground where it stands out from its bone.
fn lying(st: &Stand, m: &Mesh, at: &[Vec3], columns: &[Column]) -> Vec<[f32; 2]> {
    let main: Vec<Option<&str>> = (0..at.len()).map(|v| m.deform.of(v).iter().max_by(|a, b| a.weight.total_cmp(&b.weight)).map(|w| m.vertex_groups[w.group as usize].as_str())).collect();
    let of = |n: &str| -> Vec<Vec3> { at.iter().zip(&main).filter(|x| *x.1 == Some(n)).map(|x| *x.0).collect() };
    let hips = of("Hips");
    columns.iter().map(|c| {
        let out = [st.front, st.left * c.side, -st.front][c.place];
        if c.place == 1 { return [0.02, 0.012] }
        // how far the cloth stands out from the line between two points, and where: 0 at the first one, 1 at the second
        let off = |p: Vec3, a: Vec3, b: Vec3| { let t = (a.z - p.z) / (a.z - b.z).max(1e-6); ((p - a.lerp(b, t.clamp(0.0, 1.0))).dot(out), t) };
        // the seat carries; a sheath or a tail does not
        let mut seat: Vec<f32> = hips.iter().map(|p| (*p - st.hip).dot(out)).filter(|d| *d > 0.0).collect();
        seat.sort_unstable_by(f32::total_cmp);
        let top = (seat.get(seat.len() * 19 / 20).copied().unwrap_or(0.0) - (c.top - st.hip).dot(out)).max(0.0);
        let end = c.knee.unwrap_or(c.low);
        let need = of(c.name).into_iter().map(|p| off(p, c.top, end)).filter(|x| x.1 > 0.25).map(|(o, t)| (o - top * (1.0 - t).max(0.0)) / t.min(1.0));
        let more = if c.knee.is_some() {
            of(&format!("{}Edge", c.name)).into_iter().map(|p| off(p, c.top, end).0).fold(0.0, f32::max)
        } else {
            let tail = c.shin.unwrap_or(c.low.with_z(c.hem));
            of(&format!("{}Low", c.name)).into_iter().map(|p| off(p, c.low, tail).0).fold(0.0, f32::max)
        };
        let share = |x: f32, least: f32| (x / st.height + 0.005).clamp(least, 0.08);
        let (a, b) = (share(need.fold(0.0, f32::max), 0.02), share(more, 0.012));
        if c.knee.is_some() { [a.max(b), b] } else { [a, b] }
    }).collect()
}

/// Bones and constraints of the columns; `lift`: how far their lower ends stay above the ground, as a share of the height.
fn install(s: &mut Session, st: &Stand, rig: &str, data: &str, columns: &[Column], lift: &[[f32; 2]]) -> Result<Vec<String>> {
    let small = 0.04 * st.height;
    let mut bones: Vec<(String, Bone)> = vec![];
    let mut put = |n: String, parent: &str, head: Vec3, tail: Vec3, z: Vec3, deform: bool| {
        let mut b = Bone { parent: Some(parent.into()), head, tail, use_deform: deform, ..Default::default() };
        b.roll = b.roll_for_z(z);
        bones.push((n, b));
    };
    let to = |n: String| (Some(rig.to_string()), n);
    let mut rules: Vec<(String, Vec<Constraint>)> = vec![];
    // the hips with their turn around the vertical axis but without leaning: cloth hangs down
    put(FRAME.into(), "Hips", st.hip, st.hip + Vec3::Y * small, Vec3::Z, false);
    let mut upright = Constraint::new(ConstraintKind::LimitRotation { min: [Some(0.0), Some(0.0), None], max: [Some(0.0), Some(0.0), None] });
    upright.owner_space = Space::Pose;
    // but on somebody who lies down it goes along with the body
    let lean = [Some(HANG), Some(HANG), None];
    let mut most = Constraint::new(ConstraintKind::LimitRotation { min: lean.map(|x| x.map(|x: f32| -x)), max: lean });
    most.owner_space = Space::Local;
    rules.push((FRAME.into(), vec![upright, most]));
    // the lower ends stay above the ground
    let above = |much: f32, rest: f32| { let mut l = Constraint::new(ConstraintKind::LimitLocation { min: [None, None, Some((st.floor + much * st.height).min(rest))], max: [None; 3] }); l.owner_space = Space::Pose; l };
    let stay = |n: String| { let (target, subtarget) = to(n); Constraint::new(ConstraintKind::CopyLocation { target, subtarget, use_x: true, use_y: true, use_z: true, use_offset: false, invert_x: false, invert_y: false, invert_z: false }) };
    let pull = |n: String, long: f32| { let (target, subtarget) = to(n); Constraint::new(ConstraintKind::StretchTo { target, subtarget, rest_length: long, bulge: 0.0, keep_axis: KeepAxis::PlaneX }) };
    // the last piece of a column: `rule` moves it freely, and what of it would go into the ground is folded up
    let last = |put: &mut dyn FnMut(String, &str, Vec3, Vec3, Vec3, bool), rules: &mut Vec<(String, Vec<Constraint>)>, name: String, [head, tail]: [Vec3; 2], out: Vec3, least: f32, rule: Vec<Constraint>| {
        let (free, end) = (format!("{name}Free"), format!("{name}End"));
        put(free.clone(), FRAME, head, tail, out, false);
        rules.push((free.clone(), rule));
        put(end.clone(), FRAME, tail, tail - Vec3::Z * small, out, false);
        let mut at = stay(free.clone());
        at.head_tail = 1.0;
        rules.push((end.clone(), vec![at, above(least, tail.z)]));
        put(name.clone(), FRAME, head, tail, out, true);
        rules.push((name, vec![stay(free), pull(end, head.distance(tail))]));
    };
    for (c, [lift, least]) in columns.iter().zip(lift.iter().copied()) {
        let leg = if c.side > 0.0 { "Left" } else { "Right" };
        let out = [st.front, st.left * c.side, -st.front][c.place];
        // never further in than at rest, and hardly towards the other leg: the two halves would cross. X of these bones
        // points to the figure's right in front and to its left behind
        let limit = || {
            let inner = if c.place == 0 { -0.35 * st.half } else { 0.0 };
            let (mut min, mut max) = ([None, None, Some(0.0)], [None; 3]);
            if (c.place == 0) == (c.side < 0.0) { min[0] = Some(inner) } else { max[0] = Some(-inner) }
            let mut l = Constraint::new(ConstraintKind::LimitLocation { min, max });
            l.owner_space = Space::Local;
            l
        };
        let aim = |n: String, influence: f32| { let (target, subtarget) = to(n); let mut a = Constraint::new(ConstraintKind::DampedTrack { target, subtarget, track_axis: TrackAxis::Y }); a.influence = influence; a };
        let (knee, end) = (format!("{}Knee", c.name), format!("{}Low", c.name));
        if c.place == 1 {
            // at the side the cloth is drawn halfway along
            let joint = s.doc.armatures[data].bones[&format!("{leg}LowerLeg")].head;
            put(c.name.into(), "Hips", c.top, joint, out, true);
            rules.push((c.name.into(), vec![aim(format!("{leg}LowerLeg"), 0.65)]));
            if c.more {
                put(knee.clone(), c.name, c.low, c.low - Vec3::Z * small, out, false);
                last(&mut put, &mut rules, end, [c.low, c.low.with_z(c.hem)], out, least, vec![stay(knee), above(lift, c.low.z)]);
            }
            continue;
        }
        if let Some(p) = c.knee {
            let all = c.top.distance(c.low);
            // what reaches past the knee hangs down from it
            let down = Vec3::Z * (all - c.top.distance(p)).clamp(0.2 * small, 0.35 * (1.0 - UPPER) * all);
            put(knee.clone(), &format!("{leg}UpperLeg"), p, p - Vec3::Z * small, out, false);
            put(end.clone(), FRAME, p, p - down, out, false);
            // X of these bones goes to the side, Y down, Z out
            let mut near = limit();
            if let (true, ConstraintKind::LimitLocation { min, max }) = (c.flap, &mut near.kind) { (min[1], max[2]) = (Some(0.6 * all - (c.top.z - p.z)), Some(0.7 * all)) }
            rules.push((end.clone(), vec![stay(knee), near, above(lift, p.z)]));
            let mid = c.top + (p - c.top).normalize() * all * UPPER;
            put(c.name.into(), "Hips", c.top, mid, out, true);
            rules.push((c.name.into(), vec![aim(end.clone(), 1.0)]));
            // aimed a little below the knee the lower piece turns down smoothly while the knee comes up to it
            let tail = mid + (p - down - mid).normalize() * all * (1.0 - UPPER);
            let (mut at, mut to, mut only) = (stay(c.name.into()), aim(end, 1.0), Constraint::new(ConstraintKind::LimitRotation { min: [Some(0.0), None, None], max: [Some(2.4), None, None] }));
            (at.head_tail, to.head_tail, only.owner_space) = (1.0, 1.0, Space::Local);
            last(&mut put, &mut rules, format!("{}Edge", c.name), [mid, tail], out, least, vec![at, to, only]);
            continue;
        }
        let of = |part: &str| ["Left", "Right"].map(|leg| to(format!("{}{leg}{part}", c.name)));
        let local = |kind: ConstraintKind| { let mut l = Constraint::new(kind); (l.owner_space, l.target_space) = (Space::Local, Space::Local); l };
        let tail = c.shin.unwrap_or(if c.more { c.low.with_z(c.hem) } else { c.low - Vec3::Z * small });
        let mut rule = if c.side == 0.0 {
            // as far out as the leg that is further out, and as high as the one that is higher
            let mut rule = of("Low").map(|(target, subtarget)| local(ConstraintKind::Floor { target, subtarget, offset: 0.0 })).to_vec();
            for o in columns.iter().filter(|o| o.place == c.place && o.side != 0.0) {
                let (target, subtarget) = to(format!("{}Low", o.name));
                let mut up = Constraint::new(ConstraintKind::Floor { target, subtarget, offset: c.low.z - o.low.z });
                (up.owner_space, up.target_space) = (Space::Pose, Space::Pose);
                rule.push(up);
            }
            rule
        } else {
            // the leg seen from the upright hips; it takes the cloth along to the side, and as far out as it reaches
            let reach = format!("{}Reach", c.name);
            put(knee.clone(), &format!("{leg}UpperLeg"), c.skin[0], c.skin[0] - Vec3::Z * small, out, false);
            put(reach.clone(), FRAME, c.skin[0], c.skin[0] + tail - c.low, out, false);
            rules.push((reach.clone(), vec![stay(knee)]));
            let (target, subtarget) = to(reach);
            // in front the cloth goes up with the knee; behind it hangs from the hips
            let along = ConstraintKind::CopyLocation { target: target.clone(), subtarget: subtarget.clone(), use_x: true, use_y: c.place == 0, use_z: false, use_offset: false, invert_x: false, invert_y: false, invert_z: false };
            vec![local(along), limit(), local(ConstraintKind::Floor { target, subtarget, offset: (c.skin[0] - c.low).dot(out) })]
        };
        if c.shin.is_some() {
            if c.side == 0.0 {
                rule.extend(of("Low").map(|(target, subtarget)| local(ConstraintKind::CopyRotation { target, subtarget, use_x: true, use_y: false, use_z: false, invert_x: false, invert_y: false, invert_z: false, mix_mode: MixMode::Add })));
            } else {
                let shin = format!("{}Shin", c.name);
                put(shin.clone(), &format!("{leg}LowerLeg"), c.skin[1], c.skin[1] - Vec3::Z * small, out, false);
                rule.push(aim(shin, 1.0));
            }
            // the shin only pushes it out
            rule.push(local(ConstraintKind::LimitRotation { min: [Some(0.0), None, None], max: [Some(if c.place == 0 { 1.2 } else { 2.0 }), None, None] }));
        }
        if c.more {
            rule.push(above(lift, c.low.z));
            last(&mut put, &mut rules, end.clone(), [c.low, tail], out, least, rule);
        } else {
            rule.push(above(lift, c.low.z));
            put(end.clone(), FRAME, c.low, tail, out, false);
            rules.push((end.clone(), rule));
        }
        put(c.name.into(), "Hips", c.top, c.low, out, true);
        rules.push((c.name.into(), vec![pull(end, c.top.distance(c.low))]));
    }
    let names: Vec<String> = bones.iter().map(|b| b.0.clone()).collect();
    s.doc.armature_mut(data)?.bones.extend(bones);
    let pose = &mut s.doc.object_mut(rig)?.pose;
    for (n, r) in rules {
        pose.bones.entry(n).or_default().constraints = r;
    }
    Ok(names)
}

/// Which corners belong to something that stands off the figure between two heights: a sword at the belt, a tail. It is
/// known by its far end and followed to where it lies on the cloth.
fn standing_off(st: &Stand, mesh: &Mesh, at: &[Vec3], body: &MeshBvh, [low, high]: [f32; 2]) -> Vec<bool> {
    const WIDE: usize = 5;
    let step = 0.012 * st.height;
    let rows = ((high - low) / step).ceil().max(1.0) as usize + 1;
    let r: Vec<Vec<f32>> = (0..AROUND).into_par_iter().map(|i| (0..rows).map(|k| st.outer(body, turn(i), low + k as f32 * step).unwrap_or(0.0)).collect()).collect();
    // what is usual around there and a little above, so that the lower edge of the cloth does not count; nor does something thin
    let usual: Vec<Vec<f32>> = (0..AROUND).into_par_iter().map(|i| (0..rows).map(|k| {
        let mut v: Vec<f32> = (0..=2 * WIDE).flat_map(|d| { let c = &r[(i + AROUND + d - WIDE) % AROUND]; c[k.saturating_sub(1)..(k + 6).min(rows)].iter().copied() }).collect();
        v.sort_unstable_by(f32::total_cmp);
        v[v.len() / 2]
    }).collect()).collect();
    let above: Vec<f32> = at.par_iter().map(|p| {
        if p.z < low || p.z > high { return 0.0 }
        let (a, d) = st.polar(*p);
        d - usual[(a.rem_euclid(TAU) / TAU * AROUND as f32).round() as usize % AROUND][(((p.z - low) / step).round() as usize).min(rows - 1)]
    }).collect();
    let mut off: Vec<bool> = above.iter().map(|d| *d > 0.055 * st.height).collect();
    loop {
        let more: Vec<u32> = mesh.faces().filter(|f| f.iter().any(|v| off[*v as usize])).flat_map(|f| f.iter().copied()).filter(|v| !off[*v as usize] && above[*v as usize] > 0.012 * st.height).collect();
        if more.is_empty() { return off }
        more.into_iter().for_each(|v| off[v as usize] = true);
    }
}

/// The mesh with new weights, and how many vertices belong to the cloth.
#[allow(clippy::too_many_arguments)]
fn weigh(st: &Stand, mesh: &Mesh, at: &[Vec3], far: &[bool], (body, faces): (&MeshBvh, &[Vec<u32>]), columns: &[Column], edge: [f32; 3], belt: f32, hem_at: &(dyn Fn(f32) -> Option<f32> + Sync), own_at: &(dyn Fn(f32) -> f32 + Sync)) -> (Mesh, usize) {
    let mut m = mesh.clone();
    let mut group = |n: &str| match m.vertex_groups.iter().position(|g| g == n) {
        Some(i) => i as u32,
        None => { m.vertex_groups.push(n.into()); m.vertex_groups.len() as u32 - 1 }
    };
    let hips = group("Hips");
    let legs: Vec<u32> = ["LeftUpperLeg", "RightUpperLeg", "LeftLowerLeg", "RightLowerLeg"].map(&mut group).to_vec();
    let ids: Vec<[u32; 2]> = columns.iter().map(|c| [group(c.name), if c.more { group(&format!("{}Low", c.name)) } else if c.knee.is_some() { group(&format!("{}Edge", c.name)) } else { u32::MAX }]).collect();
    let marks: Vec<bool> = m.vertex_groups.iter().map(|g| g.starts_with("stiff.")).collect();
    let mut rows = mesh.deform.to_rows(mesh.vert_count());
    // how much each column holds in a direction
    let share = |a: f32| -> Vec<f32> {
        let s = a.abs();
        let mid = |k: usize| columns.iter().any(|c| c.place == k && c.side == 0.0);
        // how much belongs to the left, right (side 1, -1) or middle column at `x` from the middle, with the legs at `e`
        let across = |k: usize, side: f32, e: f32, x: f32| match (mid(k), side == 0.0) {
            (true, true) => 1.0 - smoothstep(0.1 * e, 0.9 * e, x.abs()),
            (true, _) => smoothstep(0.1 * e, 0.9 * e, x * side),
            _ => smoothstep(-0.5 * e, 0.5 * e, x * side),
        };
        let has = |k: usize, side: f32| columns.iter().any(|c| c.place == k && c.side == side);
        let side = if a < 0.0 { -1.0 } else { 1.0 };
        let (front, back) = (has(0, side), has(2, side));
        // with cloth on one side only it ends near the side; what has no column stays with the hips
        let (f, b) = match (front, back) {
            _ if has(1, side) => (1.0 - smoothstep(edge[0], edge[1], s), smoothstep(edge[1], edge[2], s)),
            (true, true) => { let b = smoothstep(edge[0], edge[2], s); (1.0 - b, b) }
            (true, _) => (1.0 - smoothstep(1.4, 1.9, s), 0.0),
            (_, b) => (0.0, if b { smoothstep(1.2, 1.7, s) } else { 0.0 }),
        };
        columns.iter().map(|c| match c.place {
            0 => f * across(0, c.side, edge[0], a),
            1 => if c.side == side { 1.0 - f - b } else { 0.0 },
            _ => b * across(2, c.side, PI - edge[2], (PI - s) * side),
        }).collect()
    };
    let new = |p: Vec3, old: &[VertWeight]| -> Vec<VertWeight> {
        let (a, _) = st.polar(p);
        let own = own_at(a);
        let mut sum: Vec<(u32, f32)> = vec![];
        let mut add = |g: u32, w: f32| if w > 0.0 { match sum.iter_mut().find(|x| x.0 == g) { Some(x) => x.1 += w, None => sum.push((g, w)) } };
        let share = share(a);
        let mut held = 0.0;
        for (k, c) in columns.iter().enumerate().filter(|(k, _)| share[*k] > 0.0) {
            let t = (belt - p.z) / (belt - c.low.z);
            // somebody who lies or sits lies on this cloth: over the buttocks it belongs to the hips
            let free = if c.place == 2 { smoothstep(-0.05, 0.3, (st.hip.z - p.z) / (st.hip.z - st.knee)) } else { smoothstep(-0.02, 0.16, t) };
            let on = own * share[k] * free;
            let low = if c.more { smoothstep(0.85, 1.1, t) } else if c.knee.is_some() { smoothstep(UPPER - 0.2, UPPER + 0.2, t) } else { 0.0 };
            add(ids[k][0], on * (1.0 - low));
            add(ids[k][1], on * low);
            held += on;
        }
        for w in old.iter().filter(|w| !marks[w.group as usize]) {
            // above the bones the belly stays with the hips
            let leg = legs.contains(&w.group);
            let keep = (1.0 - held) * w.weight;
            add(w.group, if leg { keep * (1.0 - own) } else { keep });
            if leg { add(hips, keep * own) }
        }
        sum.sort_by(|a, b| b.1.total_cmp(&a.1));
        sum.truncate(4);
        let all: f32 = sum.iter().map(|w| w.1).sum::<f32>().max(1e-9);
        sum.into_iter().map(|(group, w)| VertWeight { group, weight: w / all }).collect()
    };
    let up = Mesh { positions: at.to_vec().into(), ..mesh.clone() }.vert_normals();
    let cloth: Vec<bool> = at.par_iter().zip(far).zip(&up).map(|((p, far), n)| {
        if *far { return false }
        let (a, _) = st.polar(*p);
        let Some(h) = hem_at(a) else { return false };
        if p.z < h - 0.02 * st.height || p.z > belt + 0.12 * st.height {
            return false;
        }
        // at the edge itself: nearer to the cloth above it than to the leg below it
        if p.z < h + 0.006 * st.height {
            let r = |z: f32| st.outer(body, a, h + z * st.height).unwrap_or(0.0);
            let (cloth, leg) = (r(0.012), r(-0.03));
            // a shoe stands out as far as the cloth, but it looks up
            let shoe = leg > 0.9 * cloth;
            return if shoe { n.z < 0.4 && st.polar(*p).1 > cloth - 0.035 * st.height } else { st.polar(*p).1 > (cloth + leg) * 0.5 };
        }
        // the outermost layer: nothing is in front of it, or only its own other side
        let d = st.dir(a);
        body.ray(*p + d * 1e-4 * st.height, d, st.height).is_none_or(|h| h.normal.dot(d) > 0.0 && h.distance < 0.035 * st.height)
    }).collect();
    let off = standing_off(st, mesh, at, body, [st.floor, belt + 0.12 * st.height]);
    let cloth: Vec<bool> = cloth.iter().zip(&off).map(|(c, o)| *c && !o).collect();
    // single corners between others of the cloth belong to it
    let mut near = vec![[0u32; 2]; at.len()];
    let cloth = (0..2).fold(cloth, |cloth, _| {
        near.fill([0; 2]);
        for f in mesh.faces() {
            for (i, v) in f.iter().enumerate() {
                let w = f[(i + 1) % f.len()] as usize;
                for (a, b) in [(*v as usize, w), (w, *v as usize)] { near[a][0] += cloth[b] as u32; near[a][1] += 1 }
            }
        }
        cloth.iter().zip(&near).zip(far.iter().zip(&off)).map(|((c, n), (far, off))| *c || !far && !off && n[1] > 0 && n[0] * 10 >= n[1] * 7).collect()
    });
    let old = rows.clone();
    // hard parts never bend: a piece that lies on the cloth, like a rivet, hangs on one of its bones, everything else stays as it is
    let hard: Vec<Option<u32>> = rows.iter().map(|r| r.iter().find(|w| marks[w.group as usize] && w.weight > 0.5).map(|w| w.group)).collect();
    let mut piece: Vec<u32> = (0..rows.len() as u32).collect();
    fn first(piece: &mut [u32], mut v: u32) -> u32 {
        while piece[v as usize] != v { piece[v as usize] = piece[piece[v as usize] as usize]; v = piece[v as usize] }
        v
    }
    for f in mesh.faces() {
        for (i, v) in f.iter().enumerate() {
            let w = f[(i + 1) % f.len()];
            if hard[*v as usize].is_some() && hard[*v as usize] == hard[w as usize] { let (a, b) = (first(&mut piece, *v), first(&mut piece, w)); piece[a.max(b) as usize] = a.min(b) }
        }
    }
    let mut plates: IndexMap<u32, (u32, Vec<usize>)> = IndexMap::new();
    for (v, g) in hard.iter().enumerate() { if let Some(g) = g { plates.entry(first(&mut piece, v as u32)).or_insert((*g, vec![])).1.push(v) } }
    let mut whole: Vec<Option<Option<Vec<VertWeight>>>> = vec![None; rows.len()];
    for (g, vs) in plates.values() {
        let on = vs.iter().filter(|v| cloth[**v]).count() * 2 > vs.len();
        let mut sum: IndexMap<u32, f32> = IndexMap::new();
        vs.iter().filter(|_| on).flat_map(|v| new(at[*v], &old[*v])).for_each(|w| *sum.entry(w.group).or_default() += w.weight);
        // one that reaches over several bones stays with the body
        let most = sum.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).filter(|w| w.1 > 0.45 * vs.len() as f32).map(|w| w.0);
        let w = most.map(|group| vec![VertWeight { group, weight: 1.0 }, VertWeight { group: *g, weight: 1.0 }]);
        vs.iter().for_each(|v| whole[*v] = Some(w.clone()));
    }
    let mut moved = 0;
    // the inner side of the cloth moves like the outer side right before it, or it would come through
    let inner = |v: usize| -> Option<Vec<VertWeight>> {
        let d = st.dir(st.polar(at[v]).0);
        let hit = body.ray(at[v] + d * 1e-4 * st.height, d, 0.035 * st.height).filter(|h| h.normal.dot(d) > 0.0)?;
        let f = &faces[hit.face as usize];
        if f.contains(&(v as u32)) || !f.iter().all(|c| cloth[*c as usize] && whole[*c as usize].is_none()) { return None }
        let near: Vec<f32> = if let [a, b, c] = f[..] {
            let [a, b, c] = [a, b, c].map(|i| at[i as usize] - hit.position);
            [b.cross(c), c.cross(a), a.cross(b)].map(|x| x.length()).to_vec()
        } else {
            f.iter().map(|c| 1.0 / (at[*c as usize].distance_squared(hit.position) + 1e-8)).collect()
        };
        let all: f32 = near.iter().sum();
        let mut sum: Vec<VertWeight> = vec![];
        for (c, k) in f.iter().zip(near) {
            for w in new(at[*c as usize], &old[*c as usize]) {
                let much = w.weight * k / all.max(1e-12);
                match sum.iter_mut().find(|x| x.group == w.group) { Some(x) => x.weight += much, None => sum.push(VertWeight { weight: much, ..w }) }
            }
        }
        sum.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        sum.truncate(4);
        let all: f32 = sum.iter().map(|w| w.weight).sum::<f32>().max(1e-9);
        sum.iter_mut().for_each(|w| w.weight /= all);
        Some(sum)
    };
    for (v, r) in rows.iter_mut().enumerate() {
        match &whole[v] {
            Some(Some(w)) => *r = w.clone(),
            Some(None) => continue,
            None if cloth[v] => *r = inner(v).unwrap_or_else(|| new(at[v], &old[v])),
            None => {
                // a leg under the cloth bends at the knee: a trouser leg that ends below it would push through
                let p = at[v];
                let below = smoothstep(0.02, -0.03, (p.z - st.knee) / st.height);
                if below > 0.0 && hem_at(st.polar(p).0).is_some_and(|h| p.z > h) {
                    for k in 0..2 {
                        let Some(w) = r.iter_mut().find(|w| w.group == legs[k]) else { continue };
                        let much = w.weight * below;
                        w.weight -= much;
                        match r.iter_mut().find(|w| w.group == legs[k + 2]) { Some(w) => w.weight += much, None => r.push(VertWeight { group: legs[k + 2], weight: much }) }
                    }
                    r.sort_by(|a, b| b.weight.total_cmp(&a.weight));
                    let (hard, mut soft): (Vec<_>, Vec<_>) = r.iter().copied().partition(|w| marks[w.group as usize]);
                    soft.retain(|w| w.weight > 1e-4);
                    soft.truncate(4);
                    let all = soft.iter().map(|w| w.weight).sum::<f32>().max(1e-9);
                    *r = hard.into_iter().chain(soft.into_iter().map(|w| VertWeight { weight: w.weight / all, ..w })).collect();
                }
                continue;
            }
        }
        moved += 1;
    }
    m.deform = Deform::from_rows(&rows);
    (m, moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rings of eight corners, one above the other, closed at both ends.
    fn tube(at: &mut Vec<Vec3>, faces: &mut Vec<Vec<u32>>, rings: &[(Vec3, f32)]) {
        const N: u32 = 24;
        let first = at.len() as u32;
        for (c, r) in rings {
            at.extend((0..N).map(|i| { let a = i as f32 / N as f32 * TAU; *c + vec3(a.cos(), a.sin(), 0.0) * *r }));
        }
        for k in 0..rings.len() as u32 - 1 {
            faces.extend((0..N).map(|i| { let (a, b) = (first + k * N, (i + 1) % N); vec![a + i, a + b, a + N + b, a + N + i] }));
        }
        faces.push((first..first + N).rev().collect());
        let last = first + (rings.len() as u32 - 1) * N;
        faces.push((last..last + N).collect());
    }
    /// A body with two legs, 1.7 m high; `skirt`: with cloth from the belt down to this height. The legs come first.
    fn figure(skirt: Option<f32>) -> (Session, usize) {
        let mut s = Session::new();
        s.call("scene.clear", json!({})).unwrap();
        let (mut at, mut faces) = (vec![], vec![]);
        for x in [0.1, -0.1] {
            let z: Vec<(Vec3, f32)> = (0..18).map(|k| (vec3(x, 0.0, k as f32 * 0.05), 0.075)).collect();
            tube(&mut at, &mut faces, &z);
        }
        let legs = at.len();
        tube(&mut at, &mut faces, &[(vec3(0.0, 0.0, 0.86), 0.18), (vec3(0.0, 0.0, 1.2), 0.18), (vec3(0.0, 0.0, 1.7), 0.12)]);
        if let Some(z) = skirt {
            // outside down, inside up again: a cloth with two sides
            let n = 14;
            let row = |k: usize, r: f32| (vec3(0.0, 0.0, 1.0 - (1.0 - z) * k as f32 / n as f32), r);
            let mut rings: Vec<_> = (0..=n).map(|k| row(k, 0.185)).rev().collect();
            rings.splice(0..0, (0..=n).map(|k| row(k, 0.197)));
            let first = faces.len();
            tube(&mut at, &mut faces, &rings);
            faces[first..].iter_mut().for_each(|f| f.reverse());
        }
        let mut m = Mesh::from_polygons(at.clone(), &faces, &[]).unwrap();
        let mut a = Armature::default();
        let mut bone = |n: &str, up: Option<&str>, h: Vec3, t: Vec3| { a.bones.insert(n.into(), Bone { parent: up.map(String::from), head: h, tail: t, ..Default::default() }); };
        bone("Hips", None, vec3(0.0, 0.0, 0.92), vec3(0.0, 0.0, 1.1));
        for (n, x) in [("Left", 0.1), ("Right", -0.1)] {
            bone(&format!("{n}UpperLeg"), Some("Hips"), vec3(x, 0.0, 0.88), vec3(x, 0.0, 0.48));
            bone(&format!("{n}LowerLeg"), Some(&format!("{n}UpperLeg")), vec3(x, 0.0, 0.48), vec3(x, 0.0, 0.08));
            bone(&format!("{n}Foot"), Some(&format!("{n}LowerLeg")), vec3(x, 0.0, 0.08), vec3(x, -0.15, 0.02));
        }
        m.vertex_groups = a.bones.keys().cloned().collect();
        let of = |n: &str| a.bones.get_index_of(n).unwrap() as u32;
        // every vertex follows the bone that is next to it, cloth as well: that is what tears
        let rows: Vec<Vec<VertWeight>> = at.iter().map(|p| {
            let side = if p.x > 0.0 { "Left" } else { "Right" };
            let g = if p.z > 0.86 { of("Hips") } else { of(&format!("{side}{}", if p.z > 0.48 { "UpperLeg" } else { "LowerLeg" })) };
            vec![VertWeight { group: g, weight: 1.0 }]
        }).collect();
        m.deform = Deform::from_rows(&rows);
        m.validate().unwrap();
        s.doc.meshes.insert("Doll".into(), std::sync::Arc::new(m));
        s.doc.armatures.insert("Rig".into(), std::sync::Arc::new(a));
        s.doc.add_object("Rig", Object::new(ObjectData::Armature("Rig".into())));
        let mut o = Object::new(ObjectData::Mesh("Doll".into()));
        o.modifiers.push(Modifier::new(ModifierKind::Armature { object: Some("Rig".into()), use_vertex_groups: true, use_deform_preserve_volume: false }));
        s.doc.add_object("Doll", o);
        (s, legs)
    }
    fn posed(s: &mut Session, thigh: [f32; 3]) -> Vec<Vec3> {
        s.call("pose.set", json!({ "armature": "Rig", "reset": true, "bones": { "LeftUpperLeg": { "direction": thigh } } })).unwrap();
        s.eval().objects["Doll"].mesh.clone().unwrap().positions.to_vec()
    }

    #[test]
    fn cloth_goes_with_a_lifted_leg_and_hangs_behind_it() {
        let (mut s, legs) = figure(Some(0.55));
        let before = s.doc.mesh_of("Doll").unwrap().positions.clone();
        let r = s.call("asset.drape", json!({ "object": "Doll" })).unwrap().result;
        assert_eq!(r["changed"], json!(true), "{r}");
        assert_eq!(r["covers"].as_f64().unwrap(), 1.0, "{r}");
        for k in ["front", "left", "back", "right"] {
            assert!((r["edge"][k].as_f64().unwrap() - 0.55).abs() < 0.02, "{r}");
        }
        s.doc.mesh_of("Doll").unwrap().validate().unwrap();
        // at rest nothing has moved
        let rest = posed(&mut s, [0.0, 0.0, -1.0]);
        assert!(rest.iter().zip(&before).all(|(a, b)| a.distance(*b) < 1e-4));
        let edge: Vec<usize> = (legs..before.len()).filter(|v| before[*v].z < 0.56).collect();
        let part = |x: f32, y: f32| -> Vec<usize> { edge.iter().copied().filter(|v| before[*v].x * x > 0.05 && before[*v].y * y > 0.12).collect() };
        let up = posed(&mut s, [0.0, -0.8, -0.6]);
        // the thigh lies under the cloth: where the edge is now, it is before the leg
        let thigh = vec3(0.1, 0.0, 0.88);
        for v in part(1.0, -1.0) {
            let (d, q) = (vec3(0.0, -0.8, -0.6), up[v] - thigh);
            let across = (q - d * q.dot(d)).dot(vec3(0.0, -0.6, 0.8));
            assert!(across > 0.07, "vertex {v} is {across} m above the middle of the thigh");
        }
        for v in part(-1.0, 1.0).into_iter().chain(part(1.0, 1.0)).chain(part(-1.0, -1.0)) {
            assert!(up[v].distance(before[v]) < 0.05, "{} went to {}", before[v], up[v]);
        }
        // the leg goes back: the front hangs, the back is pushed
        let back = posed(&mut s, [0.0, 0.6, -0.8]);
        assert!(part(1.0, -1.0).iter().all(|v| back[*v].distance(before[*v]) < 0.06));
        assert!(part(1.0, 1.0).iter().any(|v| back[*v].y > before[*v].y + 0.1));
        // the leg itself still follows its bones
        assert!(up[..legs].iter().any(|p| p.y < -0.5));
        assert!(s.call("asset.drape", json!({ "object": "Doll" })).unwrap_err().to_string().contains("already"));
    }

    #[test]
    fn a_robe_covers_the_shins() {
        let (mut s, legs) = figure(Some(0.1));
        let before = s.doc.mesh_of("Doll").unwrap().positions.clone();
        let r = s.call("asset.drape", json!({ "object": "Doll" })).unwrap().result;
        assert_eq!(r["covers"].as_f64().unwrap(), 1.0, "{r}");
        assert!(r["bones"].as_array().unwrap().iter().any(|b| b == "ClothFrontLeftShin"), "{r}");
        let rest = posed(&mut s, [0.0, 0.0, -1.0]);
        assert!(rest.iter().zip(&before).all(|(a, b)| a.distance(*b) < 1e-4));
        // a straight leg goes forward: its shin is not seen before the robe
        let up = posed(&mut s, [0.0, -0.4, -0.917]);
        let front = |y: f32, z: f32| (legs..before.len()).filter(|v| before[*v].y < -0.17 && (before[*v].x - 0.1).abs() < 0.06 && (up[*v].z - z).abs() < 0.06).map(|v| up[v].y).fold(0.0f32, f32::min) < y;
        for p in up[..legs].iter().filter(|p| p.x > 0.0 && p.z > 0.3 && p.z < 0.8) {
            assert!(front(p.y + 0.02, p.z), "the leg comes through at {p}");
        }
    }

    #[test]
    fn the_cloth_stays_out_of_the_ground() {
        for hem in [0.55, 0.1] {
            let (mut s, legs) = figure(Some(hem));
            let before = s.doc.mesh_of("Doll").unwrap().positions.clone();
            s.call("asset.drape", json!({ "object": "Doll" })).unwrap();
            // squatting, lying on the back, lying on the belly
            for (down, bend) in [(0.5, 0.0), (0.7, -88.0), (0.7, 88.0)] {
                s.call("pose.set", json!({ "armature": "Rig", "reset": true, "bones": { "Hips": { "move": [0, 0, -down], "bend": bend } } })).unwrap();
                let now = s.eval().objects["Doll"].mesh.clone().unwrap().positions.to_vec();
                let v = (legs..now.len()).min_by(|a, b| now[*a].z.total_cmp(&now[*b].z)).unwrap();
                assert!(now[v].z > -0.012, "edge at {hem} m, bent by {bend}: {} goes to {}", before[v], now[v]);
            }
        }
    }

    #[test]
    fn hard_parts_stay_hard() {
        let (mut s, legs) = figure(Some(0.1));
        let old = s.doc.mesh_of("Doll").unwrap().clone();
        let at = old.positions.to_vec();
        // a plate on the shin that has grown together with the robe over it, as in a model from a picture, and a buckle
        // on the robe
        let on = |v: &usize, low: f32, high: f32| at[*v].x > 0.02 && at[*v].y < -0.03 && at[*v].z > low && at[*v].z < high;
        let plate: Vec<usize> = (0..legs).filter(|v| on(v, 0.18, 0.42)).collect();
        let robe: Vec<usize> = (legs..at.len()).filter(|v| on(v, 0.2, 0.28)).take(5).collect();
        let buckle: Vec<usize> = (legs..at.len()).filter(|v| on(v, 0.45, 0.62)).collect();
        // one group may hold several pieces: this one is behind the other leg
        let behind: Vec<usize> = (legs..at.len()).filter(|v| at[*v].x < -0.04 && at[*v].y > 0.1 && at[*v].z > 0.5 && at[*v].z < 0.65).collect();
        assert!(plate.len() > 10 && robe.len() == 5 && buckle.len() > 6 && behind.len() > 6);
        let mut faces: Vec<Vec<u32>> = old.faces().map(|f| f.to_vec()).collect();
        faces.extend(robe.iter().enumerate().map(|(i, v)| vec![plate[i] as u32, plate[i + 1] as u32, *v as u32]));
        let mut m = Mesh { vertex_groups: old.vertex_groups.clone(), ..Mesh::from_polygons(at.clone(), &faces, &[]).unwrap() };
        let mut rows = old.deform.to_rows(at.len());
        let leg = m.vertex_groups.iter().position(|g| g == "LeftLowerLeg").unwrap() as u32;
        let shin = [plate, robe].concat();
        for (n, vs) in [("stiff.shin_left", shin.clone()), ("stiff.buckle", [&buckle[..], &behind].concat())] {
            m.vertex_groups.push(n.into());
            let g = m.vertex_groups.len() as u32 - 1;
            for v in vs { rows[v] = vec![VertWeight { group: leg, weight: 1.0 }, VertWeight { group: g, weight: 1.0 }] }
        }
        m.deform = Deform::from_rows(&rows);
        *s.doc.mesh_of_mut("Doll").unwrap() = m;
        s.call("asset.drape", json!({ "object": "Doll" })).unwrap();
        let m = s.doc.mesh_of("Doll").unwrap();
        m.validate().unwrap();
        for v in &shin { assert_eq!(m.deform.of(*v), &rows[*v][..], "vertex {v}") }
        for (vs, name) in [(&buckle, "ClothFrontLeft"), (&behind, "ClothBackRight")] {
            let held = m.deform.of(vs[0]);
            assert!(m.vertex_groups[held[0].group as usize].starts_with(name) && held[0].weight == 1.0 && held.len() == 2);
            for v in vs { assert_eq!(m.deform.of(*v), held, "vertex {v}") }
        }
    }

    #[test]
    fn trousers_stay_as_they_are() {
        let (mut s, _) = figure(None);
        let before = s.doc.mesh_of("Doll").unwrap().clone();
        let r = s.call("asset.drape", json!({ "object": "Doll" })).unwrap().result;
        assert_eq!(r["changed"], json!(false));
        assert!(r["why"].as_str().unwrap().contains("apron"));
        assert!(std::sync::Arc::ptr_eq(&before, s.doc.mesh_of("Doll").unwrap()) && s.doc.armatures["Rig"].bones.len() == 7);
        s.call("object.add", json!({ "type": "cube", "name": "Box" })).unwrap();
        assert!(s.call("asset.drape", json!({ "object": "Box" })).unwrap_err().to_string().contains("asset.rig"));
    }
}
