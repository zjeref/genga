//! What Godot 4 wants of a person beyond the format itself.

use super::{export::{Made, TO_FILE}, ready::*, *};

/// Give the joints of a person the axes and the T-pose of Godot's own human skeleton, so that moves of other figures
/// fit without a setting. The file shows the same model and plays the same moves as before; only the pose at rest
/// is another one when the arms were not straight out. Says why when it is not a person; the file is then as before.
/// `roles`: Godot's name for each bone that is called otherwise. Answers with the turn of every joint by its name,
/// for what else is measured in the axes of a bone.
///
/// For every joint `turn` leads from its old axes to the new ones: place' = place * turn at any time.
pub fn rest_like_godot(m: &mut Made, roles: &HashMap<String, &str>) -> std::result::Result<HashMap<String, Quat>, String> {
    let joints: HashSet<usize> = list(&m.json["skins"]).iter().flat_map(|s| list(&s["joints"])).filter_map(index).collect();
    let names: HashSet<String> = list(&m.json["nodes"]).iter().map(|n| str_of(&n["name"]).to_string()).collect();
    for j in &joints {
        if let Some(to) = roles.get(str_of(&m.json["nodes"][*j]["name"])).filter(|to| !names.contains(**to)) {
            m.json["nodes"][*j]["name"] = json!(to);
        }
    }
    let nodes = list(&m.json["nodes"]).to_vec();
    let mut parent = vec![None; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        for c in list(&n["children"]).iter().filter_map(index).filter(|c| *c < nodes.len()) {
            parent[c] = Some(i);
        }
    }
    let local: Vec<Quat> = nodes.iter().map(|n| nums(&n["rotation"]).map_or(Quat::IDENTITY, |r| Quat::from_array(r).normalize())).collect();
    let wanted: HashMap<usize, (&str, Quat)> = joints.iter().filter_map(|j| {
        let b = GODOT_HUMAN.iter().find(|b| b.godot == str_of(&nodes[*j]["name"]))?;
        Some((*j, (b.godot, Quat::from_mat3(&TO_FILE) * b.rotation())))
    }).collect();
    let missing: Vec<&str> = ["Hips", "Spine", "Head", "LeftUpperArm", "RightUpperArm", "LeftUpperLeg", "RightUpperLeg"].into_iter().filter(|n| !wanted.values().any(|w| w.0 == *n)).collect();
    if !missing.is_empty() {
        return Err(format!("it has no bones called {}", missing.join(", ")));
    }
    // parents first
    let depth = |mut i: usize| { let mut d = 0; while let Some(p) = parent[i] { (i, d) = (p, d + 1); if d > nodes.len() { break } } d };
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by_cached_key(|i| depth(*i));
    // as it was, how the model is bent on the way to the T-pose, and the turns
    let one = vec![Quat::IDENTITY; nodes.len()];
    let (mut old, mut bend, mut turn) = (one.clone(), one.clone(), one);
    for i in order {
        let (up, bent) = parent[i].map_or((Quat::IDENTITY, Quat::IDENTITY), |p| (old[p], bend[p]));
        old[i] = (up * local[i]).normalize();
        bend[i] = bent;
        if let Some((name, to)) = wanted.get(&i) {
            // arms and legs are straightened, like Godot's own importer does; small differences stay
            if ["Arm", "Hand", "Leg", "Index", "Middle", "Ring", "Little"].iter().any(|n| name.contains(n)) {
                let way = Quat::from_rotation_arc((bent * old[i] * Vec3::Y).normalize(), (*to * Vec3::Y).normalize());
                if way.angle_between(Quat::IDENTITY) > 5f32.to_radians() {
                    bend[i] = (way * bent).normalize();
                }
            }
            // feet stay flat when the leg above them is straightened
            if name.ends_with("Foot") { bend[i] = Quat::IDENTITY }
            turn[i] = ((bend[i] * old[i]).inverse() * *to).normalize();
        }
    }
    let up = |i: usize| parent[i].map_or(Quat::IDENTITY, |p| turn[p]).inverse();
    let bends = |i: usize| parent[i].map_or(Quat::IDENTITY, |p| bend[p]);
    let differs = |a: Quat| a.angle_between(Quat::IDENTITY) > 1e-5;
    let clean = |q: Quat| q.normalize().to_array().map(|x| if x.abs() < 1e-7 { 0.0 } else { x });

    let ground = lowest(m);
    // ---- the skins
    for s in 0..list(&m.json["skins"]).len() {
        let of: Vec<usize> = list(&m.json["skins"][s]["joints"]).iter().filter_map(index).collect();
        let Some(rows) = index(&m.json["skins"][s]["inverseBindMatrices"]).map(|a| read::<16>(m, a)) else { continue };
        let new: Vec<[f32; 16]> = of.iter().zip(rows).map(|(j, r)| (Mat4::from_quat(turn[*j].inverse()) * Mat4::from_cols_array(&r)).to_cols_array()).collect();
        m.json["skins"][s]["inverseBindMatrices"] = json!(add(m, &new, "MAT4"));
    }
    // ---- the moves
    let mut clips = std::mem::take(&mut m.json["animations"]);
    let mut still: HashMap<usize, usize> = HashMap::new();
    let mut start = None;
    for clip in clips.as_array_mut().into_iter().flatten() {
        let mut has = HashSet::new();
        for c in 0..list(&clip["channels"]).len() {
            let target = &clip["channels"][c]["target"];
            let Some(j) = index(&target["node"]) else { continue };
            let what = str_of(&target["path"]).to_string();
            let mut sampler = clip["samplers"][index(&clip["channels"][c]["sampler"]).unwrap()].clone();
            let out = index(&sampler["output"]).unwrap();
            let new = match &*what {
                "rotation" => {
                    has.insert(j);
                    if !differs(up(j)) && !differs(turn[j]) { continue }
                    let mut last = Quat::IDENTITY;
                    let v: Vec<[f32; 4]> = read::<4>(m, out).into_iter().map(|q| {
                        let q = (up(j) * Quat::from_array(q) * turn[j]).normalize();
                        last = if q.dot(last) < 0.0 { -q } else { q };
                        last.to_array()
                    }).collect();
                    add(m, &v, "VEC4")
                }
                "translation" if differs(up(j)) => {
                    let v: Vec<[f32; 3]> = read::<3>(m, out).into_iter().map(|t| (up(j) * Vec3::from_array(t)).to_array()).collect();
                    add(m, &v, "VEC3")
                }
                _ => continue,
            };
            sampler["output"] = json!(new);
            let samplers = clip["samplers"].as_array_mut().unwrap();
            samplers.push(sampler);
            clip["channels"][c]["sampler"] = json!(samplers.len() - 1);
        }
        // a clip that leaves a joint alone means the pose from before
        for j in (0..nodes.len()).filter(|j| wanted.contains_key(j) && !has.contains(j) && differs(bends(*j).inverse() * bend[*j])) {
            let time = *start.get_or_insert_with(|| add(m, &[[0.0]], "SCALAR"));
            let value = *still.entry(j).or_insert_with(|| add(m, &[clean(up(j) * local[j] * turn[j])], "VEC4"));
            let samplers = clip["samplers"].as_array_mut().unwrap();
            samplers.push(json!({"input": time, "output": value, "interpolation": "LINEAR"}));
            let s = samplers.len() - 1;
            clip["channels"].as_array_mut().unwrap().push(json!({"sampler": s, "target": {"node": j, "path": "rotation"}}));
        }
        // samplers nobody uses any more
        let used: Vec<usize> = list(&clip["channels"]).iter().filter_map(|c| index(&c["sampler"])).collect();
        let mut kept: IndexSet<usize> = IndexSet::new();
        for (c, s) in used.into_iter().enumerate() {
            clip["channels"][c]["sampler"] = json!(kept.insert_full(s).0);
        }
        clip["samplers"] = kept.iter().map(|s| clip["samplers"][*s].clone()).collect();
    }
    if !clips.is_null() {
        m.json["animations"] = clips;
    }
    // ---- the joints, and what hangs on them
    for i in 0..nodes.len() {
        let rest = if wanted.contains_key(&i) { (parent[i].map_or(Quat::IDENTITY, |p| bend[p] * old[p] * turn[p])).inverse() * (bend[i] * old[i] * turn[i]) } else { up(i) * local[i] };
        if differs(rest.inverse() * local[i]) {
            m.json["nodes"][i]["rotation"] = json!(clean(rest));
        }
        if differs(up(i)) && let Some(t) = nums(&nodes[i]["translation"]) {
            m.json["nodes"][i]["translation"] = json!((up(i) * Vec3::from_array(t)).to_array());
        }
    }
    // bent legs that are straight now reach further down
    if let Some(up) = ground.zip(lowest(m)).map(|(was, is)| was - is).filter(|d| d.abs() > 0.002) {
        let hips = *wanted.iter().find(|w| w.1.0 == "Hips").unwrap().0;
        let old = nums(&m.json["nodes"][hips]["translation"]).map_or(Vec3::ZERO, Vec3::from_array);
        let over = parent[hips].map_or(Mat4::IDENTITY, |p| places(&m.json)[p]);
        m.json["nodes"][hips]["translation"] = json!((old + over.inverse().transform_vector3(Vec3::Y * up)).to_array());
        let mut value = None;
        for c in 0..list(&m.json["animations"]).len() {
            if list(&m.json["animations"][c]["channels"]).iter().any(|c| c["target"]["node"] == hips && c["target"]["path"] == "translation") { continue }
            let time = *start.get_or_insert_with(|| add(m, &[[0.0]], "SCALAR"));
            let value = *value.get_or_insert_with(|| add(m, &[old.to_array()], "VEC3"));
            let clip = &mut m.json["animations"][c];
            let samplers = clip["samplers"].as_array_mut().unwrap();
            samplers.push(json!({"input": time, "output": value, "interpolation": "LINEAR"}));
            let s = samplers.len() - 1;
            clip["channels"].as_array_mut().unwrap().push(json!({"sampler": s, "target": {"node": hips, "path": "translation"}}));
        }
    }
    compact(m);
    Ok(nodes.iter().zip(&turn).filter(|(_, t)| differs(**t)).map(|(n, t)| (str_of(&n["name"]).to_string(), *t)).collect())
}

/// Every node in the world, at rest.
fn places(j: &Value) -> Vec<Mat4> {
    let nodes = list(&j["nodes"]);
    let mut out = vec![Mat4::IDENTITY; nodes.len()];
    let mut todo: Vec<(usize, Mat4)> = list(&j["scenes"][0]["nodes"]).iter().filter_map(index).map(|i| (i, Mat4::IDENTITY)).collect();
    while let Some((i, up)) = todo.pop() {
        let n = &nodes[i];
        out[i] = up * nums(&n["matrix"]).map_or_else(|| Mat4::from_scale_rotation_translation(nums(&n["scale"]).map_or(Vec3::ONE, Vec3::from_array), nums(&n["rotation"]).map_or(Quat::IDENTITY, Quat::from_array), nums(&n["translation"]).map_or(Vec3::ZERO, Vec3::from_array)), |m| Mat4::from_cols_array(&m));
        todo.extend(list(&n["children"]).iter().filter_map(index).map(|c| (c, out[i])));
    }
    out
}
/// The lowest point of the bent models at rest.
fn lowest(m: &Made) -> Option<f32> {
    let at = places(&m.json);
    let mut low = f32::INFINITY;
    for n in list(&m.json["nodes"]) {
        let (Some(mesh), Some(skin)) = (index(&n["mesh"]), index(&n["skin"])) else { continue };
        let skin = &m.json["skins"][skin];
        let Some(binds) = index(&skin["inverseBindMatrices"]) else { continue };
        let bones: Vec<Mat4> = list(&skin["joints"]).iter().filter_map(index).zip(read::<16>(m, binds)).map(|(j, b)| at[j] * Mat4::from_cols_array(&b)).collect();
        for p in list(&m.json["meshes"][mesh]["primitives"]) {
            let of = |k: &str| index(&p["attributes"][k]);
            let (Some(p), Some(j), Some(w)) = (of("POSITION"), of("JOINTS_0"), of("WEIGHTS_0")) else { continue };
            if m.json["accessors"][w]["componentType"] != 5126 { return None }
            for ((p, j), w) in read::<3>(m, p).into_iter().zip(whole::<4>(m, j)).zip(read::<4>(m, w)) {
                low = low.min((0..4).map(|k| w[k] * bones.get(j[k]).map_or(0.0, |b| b.transform_point3(p.into()).y)).sum());
            }
        }
    }
    low.is_finite().then_some(low)
}
