//! Writing a character as VRM 1.0: a glTF file with human bones, expressions, springs, constraints,
//! look-at and licence. The reverse of the 1.0 half of `vrm`.

use super::{export::*, write::*, *};

/// Bones without which no program takes a character.
const NEEDED: &[&str] = &[
    "hips", "spine", "head", "leftUpperArm", "leftLowerArm", "leftHand", "rightUpperArm", "rightLowerArm", "rightHand", "leftUpperLeg", "leftLowerLeg", "leftFoot", "rightUpperLeg", "rightLowerLeg", "rightFoot",
];

/// The character that is written.
pub struct Person {
    pub object: String,
    /// with a complete `humanoid`
    pub armature: Armature,
    /// bones that keep their axes, because a constraint speaks about a slanted one
    pub turned: HashSet<String>,
    pub warnings: Vec<String>,
}

/// Find the character, and a copy of the document in which it stands at the origin in its rest pose.
pub fn prepare(doc: &Doc, o: &ExportOptions) -> Result<(Doc, Person)> {
    let wanted: IndexSet<String> = o.objects.iter().flat_map(|n| doc.with_descendants(n)).collect();
    let wanted: IndexSet<String> = wanted.iter().cloned().chain(wanted.iter().filter_map(|n| export_mesh::skeleton_of(doc, n))).collect();
    let mut found = vec![];
    let (mut lacks, mut warnings) = (vec![], vec![]);
    for (n, x) in doc.objects.iter().filter(|(n, x)| (o.objects.is_empty() && !x.hide_viewport) || wanted.contains(*n)) {
        let ObjectData::Armature(data) = &x.data else { continue };
        let Some(a) = doc.armatures.get(data) else { continue };
        let mut a = (**a).clone();
        a.humanoid.retain(|_, b| a.bones.contains_key(b));
        let missing = |a: &Armature| NEEDED.iter().copied().filter(|b| !a.humanoid.contains_key(*b)).collect::<Vec<_>>();
        if !missing(&a).is_empty() {
            // recognise the usual names
            let names: Vec<&str> = a.bones.keys().map(|k| &**k).collect();
            for (b, i) in human::guess(&names, |i| a.bones.get_index_of(a.bones[i].parent.as_ref()?)) {
                if !a.humanoid.contains_key(&b) && !a.humanoid.values().any(|v| v == names[i]) {
                    a.humanoid.insert(b, names[i].to_string());
                }
            }
        }
        // every bone below the one it belongs to, and no two the same
        let mut seen = HashSet::new();
        a.humanoid.retain(|_, b| seen.insert(b.clone()));
        let below = |b: &str, up: &str| std::iter::successors(a.bones.get(b), |b| a.bones.get(b.parent.as_ref()?)).take(a.bones.len()).any(|b| b.parent.as_deref() == Some(up));
        let loose: Vec<String> = a.humanoid.iter().filter(|(b, name)| check::human_parent(b).and_then(|p| a.humanoid.get(p)).is_some_and(|p| !below(name, p))).map(|(b, _)| b.clone()).collect();
        let bad: Vec<String> = loose.iter().filter(|b| NEEDED.contains(&&***b)).map(|b| format!("{b} is not below {}", check::human_parent(b).unwrap_or(""))).collect();
        a.humanoid.retain(|b, _| !loose.contains(b));
        match missing(&a) {
            _ if !bad.is_empty() => lacks.push(format!("\"{n}\" has its bones in another order: {}", bad.join(", "))),
            m if m.is_empty() => {
                if !loose.is_empty() {
                    warnings.push(format!("these bones of \"{n}\" hang elsewhere than in a body and were not named: {}", loose.join(", ")));
                }
                found.push((n.clone(), a));
            }
            m => lacks.push(format!("\"{n}\" lacks {}", m.join(", "))),
        }
    }
    if found.len() > 1 {
        warnings.push(format!("a VRM file holds one character; \"{}\" was written. Pass \"objects\" to choose another", found[0].0));
    }
    let Some((object, armature)) = found.into_iter().next() else {
        return Err(Error::invalid(format!("a VRM file needs a character: an armature whose \"humanoid\" names the standard bones. {}", if lacks.is_empty() { "There is no armature here".into() } else { lacks.join("; ") })));
    };

    let mut d = doc.clone();
    let place = Evaluator::new().range(&d, &[&object], &[d.scene.frame_current])?[0][0].matrix_world;
    let keys: Vec<String> = d.with_descendants(&object).into_iter().chain(doc.objects.keys().filter(|n| export_mesh::skeleton_of(doc, n).as_ref() == Some(&object)).cloned()).collect();
    for n in keys {
        let x = d.object_mut(&n)?;
        x.animation = AnimData::default();
        x.rigid_body = None;
        x.shape_keys.values_mut().for_each(|v| *v = 0.0);
    }
    still_hair(&mut d);
    let x = d.object_mut(&object)?;
    x.pose = Pose::default();
    x.expressions.clear();
    x.constraints.clear();
    (x.parent, x.parent_bone) = (None, None);
    x.matrix_parent_inverse = Mat4::IDENTITY;
    let size = place.matrix3.determinant().abs().cbrt();
    (x.location, x.rotation_mode, x.rotation_euler, x.scale) = (Vec3::ZERO, RotationMode::default(), Vec3::ZERO, Vec3::splat(if size.is_finite() && size > 0.0 { size } else { 1.0 }));

    // ---- things other programs count on
    let head = |b: &str| armature.humanoid.get(b).map(|b| armature.bones[b].head);
    if let (Some(l), Some(r)) = (head("leftUpperArm"), head("rightUpperArm")) {
        if l.x < r.x {
            warnings.push("the character does not look at -Y in its rest pose; programs that open the file will show it turned".into());
        }
        for (side, from, to) in [("left", l, head("leftHand")), ("right", r, head("rightHand"))] {
            let down = to.map_or(0.0, |t| -(t - from).normalize_or_zero().z).asin().to_degrees();
            if down.abs() > 20.0 {
                warnings.push(format!("the {side} arm points {down:.0} degrees down in the rest pose; VRM programs expect a T-pose and will pose the arm wrongly"));
            }
        }
    }
    if !doc.objects[&object].animation.is_empty() {
        warnings.push("motion is not part of a VRM file; it was left out".into());
    }
    let mut turned = HashSet::new();
    for (n, p) in &doc.objects[&object].pose.bones {
        let Some(b) = armature.bones.get(n) else { continue };
        for c in &p.constraints {
            use ConstraintKind::*;
            let axis = match &c.kind {
                DampedTrack { track_axis, .. } => direction(*track_axis),
                CopyRotation { use_x, use_y, use_z, .. } if [use_x, use_y, use_z].iter().filter(|u| ***u).count() == 1 => vec3(*use_x as u8 as f32, *use_y as u8 as f32, *use_z as u8 as f32),
                // the same turn in the axes of both
                CopyRotation { subtarget, .. } if c.target_space == Space::Local => {
                    if armature.bones.get(subtarget).is_some_and(|s| s.rest_rotation().angle_between(b.rest_rotation()) > 1e-3) {
                        turned.extend([n.clone(), subtarget.clone()]);
                    }
                    continue;
                }
                _ => continue,
            };
            if (b.rest_rotation() * axis).abs().max_element() < 0.9999 {
                turned.insert(n.clone());
            }
        }
    }
    Ok((d, Person { object, armature, turned, warnings }))
}

/// Without this hair and skirts would hang where gravity pulls them.
pub fn still_hair(d: &mut Doc) {
    for a in d.armatures.values_mut().filter(|a| !a.springs.is_empty()) {
        Arc::make_mut(a).springs.clear();
    }
}

/// Does this object go into the character's file?
pub fn belongs(doc: &Doc, person: &str, object: &str) -> bool {
    let mut at = Some(object);
    for _ in 0..500 {
        match at {
            Some(n) if n == person => return true,
            Some(n) => at = doc.objects.get(n).and_then(|o| o.parent.as_deref()),
            None => break,
        }
    }
    export_mesh::skeleton_of(doc, object).as_deref() == Some(person)
}

fn direction(a: TrackAxis) -> Vec3 {
    use TrackAxis::*;
    match a { X => Vec3::X, Y => Vec3::Y, Z => Vec3::Z, NegativeX => Vec3::NEG_X, NegativeY => Vec3::NEG_Y, NegativeZ => Vec3::NEG_Z }
}

impl Export<'_> {
    /// The VRM parts of the file, once nodes, meshes and materials are there.
    pub fn character(&mut self, original: &Doc, p: &Person) -> Value {
        let a = &p.armature;
        let first = self.bones_of[&p.object];
        let node = |b: &str| a.bones.get_index_of(b).map(|i| first + i);
        let human: serde_json::Map<String, Value> = HUMAN_BONES.iter().filter_map(|b| Some((b.to_string(), json!({"node": node(a.humanoid.get(*b)?)?})))).collect();
        let props = original.objects[&p.object].props.get("vrm").cloned().unwrap_or_default();
        let mut v = json!({"specVersion": "1.0", "meta": self.meta(&p.object, &props), "humanoid": {"humanBones": human}});
        if let Some(l) = look_at(&props["look_at"]) {
            v["lookAt"] = l;
        }
        let e = self.expressions(a);
        if !e.is_empty() {
            v["expressions"] = Value::Object(e);
        }
        self.extensions.insert("VRMC_vrm");
        let mut all = json!({"VRMC_vrm": v});
        if let Some(s) = self.springs(a, first) {
            self.extensions.insert("VRMC_springBone");
            all["VRMC_springBone"] = s;
        }
        self.constraints(original, p, first);
        all
    }

    fn meta(&mut self, object: &str, props: &Value) -> Value {
        let m = &props["meta"];
        let mut out = serde_json::Map::new();
        out.insert("name".into(), json!(object));
        let text = |k: &str| Some(str_of(&m[k])).filter(|s| !s.trim().is_empty());
        if m.get("licenseUrl").is_some() || m.get("authors").is_some() {
            const TEXTS: &[&str] = &["name", "version", "copyrightInformation", "contactInformation", "thirdPartyLicenses", "otherLicenseUrl"];
            const SWITCHES: &[&str] = &["allowExcessivelyViolentUsage", "allowExcessivelySexualUsage", "allowPoliticalOrReligiousUsage", "allowAntisocialOrHateUsage", "allowRedistribution"];
            for (k, v) in m.as_object().into_iter().flatten() {
                let fits = match &**k {
                    "authors" | "references" => v.as_array().is_some_and(|a| !a.is_empty() && a.iter().all(|t| t.is_string())),
                    k if TEXTS.contains(&k) => !str_of(v).trim().is_empty(),
                    k if SWITCHES.contains(&k) => v.is_boolean(),
                    k => check::LICENCE_WORDS.iter().any(|w| w.0 == k && w.1.contains(&str_of(v))),
                };
                if fits {
                    out.insert(k.clone(), v.clone());
                }
            }
        } else if m.is_object() {
            // 0.x said the same with other words
            for (to, from) in [("name", "title"), ("version", "version"), ("contactInformation", "contactInformation")] {
                out.extend(text(from).map(|t| (to.to_string(), json!(t))));
            }
            out.extend(text("author").map(|t| ("authors".to_string(), json!([t]))));
            out.extend(text("reference").map(|t| ("references".to_string(), json!([t]))));
            let yes = |k: &str| str_of(&m[k]) == "Allow";
            out.insert("avatarPermission".into(), json!(match str_of(&m["allowedUserName"]) {
                "Everyone" => "everyone",
                "ExplicitlyLicensedPerson" => "onlySeparatelyLicensedPerson",
                _ => "onlyAuthor",
            }));
            out.insert("allowExcessivelyViolentUsage".into(), json!(yes("violentUssageName")));
            out.insert("allowExcessivelySexualUsage".into(), json!(yes("sexualUssageName")));
            out.insert("commercialUsage".into(), json!(if yes("commercialUssageName") { "personalProfit" } else { "personalNonProfit" }));
            let licence = str_of(&m["licenseName"]);
            let free = matches!(licence, "CC0" | "CC_BY" | "CC_BY_NC" | "CC_BY_SA" | "CC_BY_NC_SA");
            out.insert("creditNotation".into(), json!(if licence == "CC0" { "unnecessary" } else { "required" }));
            out.insert("allowRedistribution".into(), json!(free || licence.starts_with("CC_BY")));
            out.insert("modification".into(), json!(if free { "allowModificationRedistribution" } else { "prohibited" }));
            let named = match licence {
                "CC0" => Some("https://creativecommons.org/publicdomain/zero/1.0/".to_string()),
                l => l.strip_prefix("CC_").map(|l| format!("https://creativecommons.org/licenses/{}/4.0/", l.to_lowercase().replace('_', "-"))),
            };
            out.extend(text("otherLicenseUrl").map(String::from).or(named).map(|u| ("otherLicenseUrl".to_string(), json!(u))));
        }
        let authors: Vec<Value> = list(&out.get("authors").cloned().unwrap_or_default()).iter().filter(|a| !str_of(a).trim().is_empty()).cloned().collect();
        if authors.is_empty() {
            self.warn(format!("the file says \"unknown\" as the author and allows use by the author only; set the property \"vrm\" of \"{object}\", e.g. {{\"meta\": {{\"authors\": [\"...\"], \"avatarPermission\": \"everyone\"}}}}"));
        }
        out.insert("authors".into(), if authors.is_empty() { json!(["unknown"]) } else { json!(authors) });
        // the text that explains these words; nothing else is allowed here
        out.insert("licenseUrl".into(), json!("https://vrm.dev/licenses/1.0/"));
        Value::Object(out)
    }

    fn expressions(&mut self, a: &Armature) -> serde_json::Map<String, Value> {
        let (mut preset, mut custom) = (serde_json::Map::new(), serde_json::Map::new());
        // expressions that move bones exist only here
        for (name, e) in a.expressions.iter().filter(|(_, e)| e.bones.is_empty()) {
            let mut j = serde_json::Map::new();
            let mut shapes = vec![];
            for b in &e.shape_keys {
                match self.morphs.get(&b.object).and_then(|(n, keys)| Some((n, keys.iter().position(|k| *k == b.shape_key)?))) {
                    Some((n, i)) => shapes.push(json!({"node": n, "index": i, "weight": short(b.weight.clamp(0.0, 1.0))})),
                    None => self.warn(format!("expression \"{name}\": the shape key \"{}\" of \"{}\" is not in the file", b.shape_key, b.object)),
                }
            }
            let (colors, moves) = self.material_binds(name, &e.materials);
            for (k, v) in [("morphTargetBinds", shapes), ("materialColorBinds", colors), ("textureTransformBinds", moves)] {
                if !v.is_empty() {
                    j.insert(k.into(), Value::Array(v));
                }
            }
            if e.is_binary {
                j.insert("isBinary".into(), json!(true));
            }
            for (k, o) in [("overrideBlink", e.override_blink), ("overrideLookAt", e.override_look_at), ("overrideMouth", e.override_mouth)] {
                match o {
                    ExpressionOverride::None => {}
                    ExpressionOverride::Block => { j.insert(k.into(), json!("block")); }
                    ExpressionOverride::Blend => { j.insert(k.into(), json!("blend")); }
                }
            }
            if EXPRESSIONS.contains(&&**name) { &mut preset } else { &mut custom }.insert(name.clone(), Value::Object(j));
        }
        [("preset", preset), ("custom", custom)].into_iter().filter(|x| !x.1.is_empty()).map(|(k, v)| (k.to_string(), Value::Object(v))).collect()
    }
    /// What the changed node settings do to the material as it is in the file: colours and shifts.
    fn material_binds(&mut self, name: &str, binds: &[MaterialBind]) -> (Vec<Value>, Vec<Value>) {
        let mut by: IndexMap<&str, Vec<&MaterialBind>> = IndexMap::new();
        binds.iter().for_each(|b| by.entry(&b.material).or_default().push(b));
        let (mut colors, mut moves) = (vec![], vec![]);
        for (material, binds) in by {
            let written = self.materials.written(material);
            if written.is_empty() {
                continue; // nothing in the file shows it
            }
            let mut d = self.doc.clone();
            for b in &binds {
                if props::set(&mut d, Kind::Material, material, &b.path, json!(b.value)).or_else(|_| props::set(&mut d, Kind::Material, material, &b.path, b.value.first().map_or(Value::Null, |v| json!(v)))).is_err() {
                    self.warn(format!("expression \"{name}\": \"{}\" of the material \"{material}\" cannot be changed", b.path));
                }
            }
            let (Some(from), Some(to)) = (self.materials.described(self.doc, material), self.materials.described(&d, material)) else { continue };
            let toon = |j: &Value, k: &str| nums::<3>(&j["extensions"]["VRMC_materials_mtoon"][k]).unwrap_or([0.0; 3]).to_vec();
            let glow = |j: &Value| {
                let k = num(&j["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"], 1.0);
                nums::<3>(&j["emissiveFactor"]).unwrap_or([0.0; 3]).map(|c| c * k).to_vec()
            };
            let base = |j: &Value| nums::<4>(&j["pbrMetallicRoughness"]["baseColorFactor"]).unwrap_or([1.0; 4]).to_vec();
            let pairs = [
                ("color", base(&from), base(&to)), ("emissionColor", glow(&from), glow(&to)), ("shadeColor", toon(&from, "shadeColorFactor"), toon(&to, "shadeColorFactor")), ("matcapColor", toon(&from, "matcapFactor"), toon(&to, "matcapFactor")),
                ("rimColor", toon(&from, "parametricRimColorFactor"), toon(&to, "parametricRimColorFactor")), ("outlineColor", toon(&from, "outlineColorFactor"), toon(&to, "outlineColorFactor")),
            ];
            let mut any = false;
            for (kind, a, mut b) in pairs {
                if a != b {
                    any = true;
                    b.resize(4, 1.0);
                    b.iter_mut().for_each(|c| *c = c.clamp(0.0, 1e6));
                    colors.extend(written.iter().map(|i| json!({"material": i, "type": kind, "targetValue": shorts(&b)})));
                }
            }
            // where the pictures are
            let places = |j: &Value| [&j["pbrMetallicRoughness"]["baseColorTexture"], &j["extensions"]["VRMC_materials_mtoon"]["shadeMultiplyTexture"], &j["emissiveTexture"], &j["normalTexture"]].into_iter().find(|t| t.is_object()).map(|t| {
                let x = &t["extensions"]["KHR_texture_transform"];
                (nums::<2>(&x["offset"]).unwrap_or([0.0; 2]), nums::<2>(&x["scale"]).unwrap_or([1.0; 2]))
            });
            if let (Some(a), Some(b)) = (places(&from), places(&to)) {
                if a != b {
                    any = true;
                    moves.extend(written.iter().map(|i| json!({"material": i, "offset": shorts(&b.0.map(|v| v.clamp(-1e6, 1e6))), "scale": shorts(&b.1.map(|v| v.clamp(-1e6, 1e6)))})));
                }
            }
            if !any {
                self.warn(format!("expression \"{name}\": its change of the material \"{material}\" has no counterpart in VRM"));
            }
        }
        (colors, moves)
    }

    fn springs(&mut self, a: &Armature, first: usize) -> Option<Value> {
        let mut colliders: Vec<Value> = vec![];
        let mut groups: Vec<(Vec<usize>, Value)> = vec![];
        let mut springs = vec![];
        let moving: HashSet<&String> = a.springs.iter().flat_map(|s| &s.bones).collect();
        let mut taken: HashSet<usize> = HashSet::new();
        for s in &a.springs {
            // joints from the root to the tip, each once
            let mut chain: Vec<usize> = vec![];
            for i in s.bones.iter().filter_map(|b| a.bones.get_index_of(b)) {
                let mut up = a.bones[i].parent.as_ref();
                let follows = chain.last().is_none_or(|l| std::iter::from_fn(|| { let p = a.bones.get_full(up?)?; up = p.2.parent.as_ref(); Some(p.0) }).take(a.bones.len()).any(|p| p == *l));
                if !follows || !taken.insert(i) {
                    self.warn(format!("spring \"{}\": the bone \"{}\" does not continue the chain or swings in another one; it was left out", s.name, a.bones.get_index(i).unwrap().0));
                    continue;
                }
                chain.push(i);
            }
            let Some(last) = chain.last().copied() else { continue };
            let (name, b) = a.bones.get_index(last).unwrap();
            // the last joint only says where the chain ends
            let tail = match a.bones.iter().position(|(n, c)| c.parent.as_ref() == Some(name) && !moving.contains(n)).filter(|t| taken.insert(*t)) {
                Some(t) => first + t,
                None => {
                    let up = self.nodes[first + last].world;
                    let at = up * Affine3A::from_mat3(self.nodes[first + last].post.transpose());
                    let end = Affine3A { matrix3: up.matrix3, translation: at.transform_point3a(Vec3A::Y * b.length()) };
                    self.node(&format!("{name}_end"), Some(first + last), Source::Fixed, Mat3::IDENTITY, end)
                }
            };
            let dir = (TO_FILE * s.gravity_dir).normalize_or(Vec3::NEG_Y);
            let mut joints: Vec<Value> = chain.iter().map(|i| json!({"node": first + i, "hitRadius": short(s.radius.max(0.0)), "stiffness": short(s.stiffness.max(0.0)), "gravityPower": short(s.gravity), "gravityDir": shorts(&dir.to_array()), "dragForce": short(s.drag.clamp(0.0, 1.0))})).collect();
            joints.push(json!({"node": tail}));
            let mut j = json!({"name": s.name, "joints": joints});
            let mut mine: Vec<usize> = vec![];
            for c in &s.colliders {
                let Some(i) = a.bones.get_index_of(&c.bone) else { continue };
                let turn = self.nodes[first + i].post.transpose();
                let at = |v: Vec3| shorts(&(turn * v).to_array());
                let shape = if c.offset == c.tail { json!({"sphere": {"offset": at(c.offset), "radius": short(c.radius)}}) } else { json!({"capsule": {"offset": at(c.offset), "radius": short(c.radius), "tail": at(c.tail)}}) };
                let c = json!({"node": first + i, "shape": shape});
                mine.push(colliders.iter().position(|x| *x == c).unwrap_or_else(|| { colliders.push(c); colliders.len() - 1 }));
            }
            let mut once = HashSet::new();
            mine.retain(|c| once.insert(*c));
            if !mine.is_empty() {
                let g = groups.iter().position(|g| g.0 == mine).unwrap_or_else(|| {
                    groups.push((mine.clone(), json!({"name": format!("Colliders {}", groups.len() + 1), "colliders": mine})));
                    groups.len() - 1
                });
                j["colliderGroups"] = json!([g]);
            }
            springs.push(j);
        }
        if springs.is_empty() {
            return None;
        }
        let mut out = json!({"specVersion": "1.0"});
        if !colliders.is_empty() {
            out["colliders"] = json!(colliders);
            out["colliderGroups"] = groups.into_iter().map(|g| g.1).collect();
        }
        out["springs"] = json!(springs);
        Some(out)
    }

    fn constraints(&mut self, original: &Doc, p: &Person, first: usize) {
        let a = &p.armature;
        for (name, pose) in &original.objects[&p.object].pose.bones {
            let Some(i) = a.bones.get_index_of(name) else { continue };
            // an axis of the bone as an axis of the node
            let back = self.nodes[first + i].post.transpose();
            let axis = |k: Vec3| {
                let v = back * k;
                let k = (0..3).max_by(|a, b| v[*a].abs().total_cmp(&v[*b].abs())).unwrap();
                (["X", "Y", "Z"][k], if v[k] > 0.0 { "Positive" } else { "Negative" })
            };
            let source = |t: &Option<String>, s: &str| a.bones.get_index_of(s).filter(|_| t.as_ref() == Some(&p.object)).map(|s| first + s);
            let mut made: Option<Value> = None;
            for c in pose.constraints.iter().filter(|c| !c.mute && c.influence > 0.0) {
                let local = matches!((c.owner_space, c.target_space), (Space::Local, Space::LocalOwnerOrient | Space::Local));
                let weight = short(c.influence.clamp(0.0, 1.0));
                let one = match &c.kind {
                    ConstraintKind::CopyRotation { target, subtarget, use_x, use_y, use_z, invert_x: false, invert_y: false, invert_z: false, mix_mode: MixMode::Replace } if local => source(target, subtarget).and_then(|s| match (use_x, use_y, use_z) {
                        (true, true, true) => Some(json!({"rotation": {"source": s, "weight": weight}})),
                        // a roll is copied as it looks from outside
                        _ if c.target_space == Space::Local && a.bones[subtarget].rest_rotation().angle_between(a.bones[i].rest_rotation()) > 1e-3 => None,
                        _ => {
                            let k = [(use_x, Vec3::X), (use_y, Vec3::Y), (use_z, Vec3::Z)].into_iter().filter(|k| *k.0).map(|k| k.1).collect::<Vec<_>>();
                            let [k] = k[..] else { return None };
                            Some(json!({"roll": {"source": s, "rollAxis": axis(k).0, "weight": weight}}))
                        }
                    }),
                    ConstraintKind::DampedTrack { target, subtarget, track_axis } => source(target, subtarget).map(|s| {
                        let (n, way) = axis(direction(*track_axis));
                        json!({"aim": {"source": s, "aimAxis": format!("{way}{n}"), "weight": weight}})
                    }),
                    _ => None,
                };
                match one {
                    Some(x) if made.is_none() => made = Some(x),
                    _ => self.warn(format!("bone \"{name}\": the constraint \"{}\" cannot be said in VRM and was left out", if c.name.is_empty() { c.kind.label() } else { &c.name })),
                }
            }
            if let Some(c) = made {
                self.extensions.insert("VRMC_node_constraint");
                self.nodes[first + i].more.insert("extensions".into(), json!({"VRMC_node_constraint": {"specVersion": "1.0", "constraint": c}}));
            }
        }
    }
}

fn look_at(l: &Value) -> Option<Value> {
    if !l.is_object() {
        return None;
    }
    let range = |k: &str| json!({"inputMaxValue": short(num(&l[k]["input_max"], 90.0)), "outputScale": short(num(&l[k]["output"], 10.0))});
    let offset = TO_FILE * Vec3::from(nums::<3>(&l["offset_from_head"]).unwrap_or([0.0; 3]));
    Some(json!({"offsetFromHeadBone": shorts(&offset.to_array()), "type": if l["type"] == "expression" { "expression" } else { "bone" }, "rangeMapHorizontalInner": range("horizontal_inner"), "rangeMapHorizontalOuter": range("horizontal_outer"), "rangeMapVerticalDown": range("vertical_down"), "rangeMapVerticalUp": range("vertical_up")}))
}
