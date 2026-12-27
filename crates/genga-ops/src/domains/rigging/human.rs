//! People, goblins, robots: whatever has two legs and two arms.

use super::*;
use genga_vision::{joints::{self, *}, person, rig as build, views::Body, *};

/// Give a human-like mesh a skeleton, so that it can be posed and animated: works for models made from pictures, scans, old files. It stands with its arms away from the body and its legs apart.
///
/// The same as asset.rig with `kind` "human". The answer has a picture with the joints drawn in: check it. If a joint is wrong, call it again with that joint in `points`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::domains) struct Character {
    /// the mesh, or all meshes of one character (body, clothes, hair)
    object: Option<Names>,
    /// name of the new armature
    name: Option<String>,
    /// joints that you know better, in world space: {"leftKnee": [x, y, z]}. left = the character's left. nose, leftEye, leftEar, leftShoulder, leftElbow, leftWrist, leftHip, leftKnee, leftAnkle, leftToe, and right...
    points: Option<BTreeMap<String, [f32; 3]>>,
    /// find the fingers (default true); false = hands are one bone
    fingers: Option<bool>,
    /// "network" (default) = neural networks look at the figure, trained on pictures with non-commercial terms, check before you sell (vision.setup); "shape" = from the shape alone, for a figure with its arms away from the body and its legs apart
    joints: Option<LookWith>,
    /// throw away the skeleton it has
    #[serde(default)]
    replace: bool,
    /// where to save the picture
    picture: Option<String>,
}
pub(in crate::domains) fn character(s: &mut Session, p: Character) -> Result<Value> {
    super::rig(s, Rig { object: p.object, kind: Some(Kind::Human), joints: p.joints, points: p.points, stiff: None, held: None, name: p.name, fingers: p.fingers, replace: p.replace, picture: p.picture })
}

/// Bones that the maker of a mesh has placed already, in its custom property `joints`: {"LeftEye": {"head": [x, y, z],
/// "tail": [x, y, z]}} in the space of the object. In world space here.
fn given(s: &mut Session, objects: &[String]) -> Result<IndexMap<String, [Vec3; 2]>> {
    let mut out = IndexMap::new();
    for n in objects {
        let to = s.matrix_world(n)?;
        let Some(Value::Object(list)) = s.doc.object(n)?.props.get(JOINTS).cloned() else { continue };
        for (bone, v) in list {
            let point = |k: &str| serde_json::from_value::<[f32; 3]>(v[k].clone()).ok().map(Vec3::from).filter(|p| p.is_finite());
            let (Some(head), Some(tail)) = (point("head"), point("tail")) else {
                return Err(Error::invalid(format!("the custom property `{JOINTS}` of \"{n}\" has no head and tail [x, y, z] for {bone}")));
            };
            if !GODOT_HUMAN.iter().any(|b| b.godot == bone) {
                return Err(Error::not_found("bone of the humanoid profile", &bone, GODOT_HUMAN.iter().map(|b| b.godot)));
            }
            out.insert(bone, [head, tail].map(|p| to.transform_point3(p)));
        }
    }
    // parents first
    out.sort_by_key(|n, _| GODOT_HUMAN.iter().position(|b| b.godot == n));
    Ok(out)
}
/// The points of the body that those bones say.
fn from_given(j: &mut Joints, given: &IndexMap<String, [Vec3; 2]>) {
    for (s, side) in ["Left", "Right"].into_iter().enumerate() {
        let mut put = |i: usize, p: Vec3| j.at[i] = Some(Spot { at: p, sure: 1.0 });
        if let Some(b) = given.get(&format!("{side}Hand")) { put(at::WRIST[s], b[0]); put(at::HAND[s], b[0]); }
        if let Some(b) = given.get(&format!("{side}Eye")) { put(at::EYE[s], b[0]); }
        for (k, f) in ["Thumb", "Index", "Middle", "Ring", "Little"].into_iter().enumerate() {
            let parts = if k == 0 { ["Metacarpal", "Proximal", "Distal"] } else { ["Proximal", "Intermediate", "Distal"] };
            for (i, p) in parts.into_iter().enumerate() {
                if let Some(b) = given.get(&format!("{side}{f}{p}")) {
                    put(at::HAND[s] + 1 + k * 4 + i, b[0]);
                    if i == 2 { put(at::HAND[s] + 4 + k * 4, b[1]); }
                }
            }
        }
    }
}
/// Given bones stand exactly where they were given; a hand with four fingers gets four.
fn place_given(a: &mut Armature, to_rig: Affine3A, given: &IndexMap<String, [Vec3; 2]>) {
    for (n, b) in given {
        let [head, tail] = b.map(|p| to_rig.transform_point3(p));
        if head.distance(tail) < 1e-5 { continue; }
        let parent = GODOT_HUMAN.iter().find(|b| b.godot == n).map(|b| b.parent.to_string()).filter(|p| a.bones.contains_key(p));
        let z = a.bones.get(n).or(parent.as_ref().and_then(|p| a.bones.get(p))).map_or(Vec3::NEG_Y, |b| b.rest_rotation() * Vec3::Z);
        let e = a.bones.entry(n.clone()).or_insert_with(|| Bone { parent, ..Default::default() });
        (e.head, e.tail, e.use_connect) = (head, tail, false);
        e.roll = e.roll_for_z(z);
    }
}

pub(super) fn rig(s: &mut Session, job: &Job) -> Result<Value> {
    let points = known_points(&job.points)?;
    let given = given(s, &job.objects)?;
    let e = s.eval();
    let body = Body::of(&s.doc, &e, Some(&job.objects));
    let height = body.bounds.size().z;
    let mut j = if job.network {
        s.note(format!("the joints come from neural networks {}; \"joints\": \"shape\" works without them", genga_vision::models::TERMS));
        let people = People::load(Need { parts: true, ..Default::default() }).map_err(|e| Error::invalid(format!("{e}. Or pass \"joints\": \"shape\": that needs no network")))?;
        joints::find(&body, &people, &mut |k| s.progress(k * 0.8, "looking for the joints"))?
    } else {
        s.progress(0.3, "looking for arms, legs and head")?;
        match person::shape(&body) {
            Ok(j) => j,
            // enough is known without looking
            Err(_) if build::NEEDED.iter().all(|i| points.iter().any(|p| p.0 == *i)) => person::nothing(&body),
            Err(e) => return Err(Error::invalid(format!("{e}. A figure is found by its shape when it stands upright (Z up), looks to -Y, holds its arms away from the body and its legs apart. Otherwise give its joints in `points` (leftShoulder, leftElbow, leftWrist, leftHip, leftKnee, leftAnkle, right...), or pass \"joints\": \"network\""))),
        }
    };
    if j.sure < 0.2 && points.len() < 12 {
        return Err(Error::invalid(format!(
            "this does not look like a standing human figure (certainty {:.0} %). It has to stand upright with Z up (object.transform turns it) and have two arms and two legs. For anything else pass `kind`",
            j.sure * 100.0
        )));
    }
    let (_, bvh) = joints::surface(&body);
    let known = |j: &mut Joints| points.iter().for_each(|(i, at)| j.at[*i] = Some(Spot { at: *at, sure: 1.0 }));
    known(&mut j);
    let moved: Vec<String> = joints::settle(&mut j, &body, height).into_iter().filter(|m| m.1 > 0.03 * height && points.iter().all(|p| p.0 != m.0))
        .filter_map(|(i, d)| Some(format!("{} {:.1} %", build::POINT_NAMES.iter().find(|n| n.1 == i)?.0, d / height * 100.0))).collect();
    if !moved.is_empty() {
        s.note(format!("moved into the middle of the arm or leg, in % of the height: {}. Look at the picture", moved.join(", ")));
    }
    from_given(&mut j, &given);
    known(&mut j);
    let mut made = build::build(&j, &bvh, &body.bounds, job.fingers)?;
    place_given(&mut made.armature, made.place.inverse(), &given);
    made.warnings.iter().for_each(|w| s.note(w.clone()));
    if j.sure < 0.45 {
        s.note("some joints are guesses; look at the picture and correct them with `points`");
    }
    s.progress(0.85, "binding the mesh")?;
    if !matches!(job.stiff, Stiff::Found(false)) {
        layers::outline(s, &job.objects)?;
    }
    let whole = Whole::of(s, &job.objects)?;
    let (name, hard, skin) = install(s, job, &whole, made.armature, made.place, Kind::Human)?;
    for (n, side) in job.held.iter().zip(["Right", "Left"]) {
        hold(s, &name, n, side)?;
    }
    s.progress(0.95, "drawing the joints")?;
    let a = s.doc.armature(&name)?.clone();
    let shown: Vec<String> = job.objects.iter().chain(&job.held).cloned().collect();
    let e = s.eval();
    let all = Body::of(&s.doc, &e, Some(&shown));
    let path = show(job, sketch::bones(&all, &a, &made.place, j.front))?;
    let guessed = !job.network && at::HIP.iter().any(|i| j.at[*i].is_some_and(|s| s.sure <= person::GUESSED));
    let found: serde_json::Map<String, Value> = build::POINT_NAMES.iter().filter_map(|(n, i)| Some((n.to_string(), xyz(j.get(*i)?)))).collect();
    let mut answer = json!({
        "armature": name, "parts": job.held, "bones": a.bones.len(), "height": num(height), "certainty": ((j.sure * 100.0).round() / 100.0), "fingers": { "left": made.fingers[0], "right": made.fingers[1] },
        "facing_degrees": num(j.front.x.atan2(-j.front.y).to_degrees()), "points": found, "stiff": hard, "skin": skin, "picture": path,
        "next": "look at the picture; then asset.move, pose.set or an act.* operator moves it"
    });
    if guessed {
        s.note("the legs are covered: hips, knees and feet are guessed from the outline; look at the picture and correct them with `points`");
        answer["legs"] = json!("guessed");
    }
    Ok(answer)
}

/// Put a thing into a hand: the origin where the fingers close, its long axis Z out at the thumb, its front -Y
/// the way the fist looks.
fn hold(s: &mut Session, rig: &str, thing: &str, side: &str) -> Result<()> {
    let a = s.doc.armature(rig)?.clone();
    let bone = format!("{side}Hand");
    let hand = &a.bones[&bone];
    let turn = hand.rest_rotation();
    let thumb = turn * Vec3::X * if side == "Right" { 1.0 } else { -1.0 };
    let (along, palm) = (turn * Vec3::Y, turn * Vec3::Z);
    let fingers: Vec<&Bone> = ["Index", "Middle", "Ring", "Little"].iter().filter_map(|f| a.bones.get(&format!("{side}{f}Proximal"))).collect();
    let grip = if fingers.is_empty() {
        hand.head + along * hand.length() * 0.75 + palm * hand.length() * 0.25
    } else {
        let n = fingers.len() as f32;
        let (k, t) = (fingers.iter().map(|b| b.head).sum::<Vec3>() / n, fingers.iter().map(|b| b.tail).sum::<Vec3>() / n);
        k.lerp(t, 0.5) + palm * k.distance(t) * 0.35
    };
    let place = s.matrix_world(rig)?;
    let size = s.matrix_world(thing)?.to_scale_rotation_translation().0;
    // a handle lies across the palm at a slant: the far end points a little back to the elbow
    let turn = Quat::from_axis_angle(thumb.cross(-along).normalize_or(Vec3::X), 0.12) * Quat::from_mat3(&Mat3::from_cols((-along).cross(thumb), -along, thumb));
    // blades and hammer heads point where the hand strikes, the longer side first
    let b = s.doc.mesh_of(thing).map(|m| m.bounds()).unwrap_or(Aabb::EMPTY);
    let (x, y) = (b.max.x - b.min.x, b.max.y - b.min.y);
    let turn = turn * Quat::from_rotation_z(match (x > 1.15 * y, b.max.x < -b.min.x, b.max.y > -1.1 * b.min.y) {
        (true, false, _) => -std::f32::consts::FRAC_PI_2,
        (true, true, _) => std::f32::consts::FRAC_PI_2,
        (false, _, true) => std::f32::consts::PI,
        _ => 0.0,
    });
    let o = s.doc.object_mut(thing)?;
    (o.parent, o.parent_bone, o.matrix_parent_inverse) = (Some(rig.into()), Some(bone), Mat4::IDENTITY);
    s.set_matrix_world(thing, place * Affine3A::from_scale_rotation_translation(size, turn, grip))
}

fn known_points(p: &BTreeMap<String, [f32; 3]>) -> Result<Vec<(usize, Vec3)>> {
    p.iter().map(|(n, v)| {
        let i = build::POINT_NAMES.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).ok_or_else(|| Error::not_found("joint", n, build::POINT_NAMES.iter().map(|p| p.0)))?.1;
        Ok((i, Vec3::from(*v)))
    }).collect()
}
