//! Understands calls that are almost right: other names for operators and parameters that people and
//! models bring along from Blender and elsewhere, numbers written as text, vectors as {x, y, z}.
//! Every repair is told to the caller, so that the next call is right.

use genga_core::*;
use genga_ops::{OpDef, Result, fits, registry};

const OPS: &[(&str, &str)] = &[
    ("object.add", "object.create object.new object.insert object.primitive mesh.add mesh.primitive mesh.add_primitive primitive.add add_object create_object add"),
    ("object.transform", "object.move object.translate object.rotate object.scale object.resize object.set object.set_location object.set_transform object.position object.update object.modify transform transform.translate transform.rotate transform.resize move rotate scale"),
    ("object.delete", "object.remove object.destroy delete remove delete_object"),
    ("object.duplicate", "object.copy object.clone object.array duplicate copy"),
    ("object.rename", "object.name object.set_name"),
    ("object.shade", "object.shade_smooth object.shade_flat object.smooth"),
    ("object.origin", "object.origin_set object.set_origin"),
    ("object.parent", "object.parent_set object.set_parent object.attach"),
    ("object.unparent", "object.parent_clear object.detach"),
    ("object.apply", "object.transform_apply object.apply_transform object.freeze"),
    ("place.look_at", "object.look_at camera.look_at camera.point_at camera.aim light.look_at object.aim object.point_at"),
    ("place.drop", "object.drop object.snap_to_ground place.ground"),
    ("place.on", "object.place object.place_on place.put place.stack object.snap"),
    ("place.grid", "object.grid object.array_grid"),
    ("place.ring", "place.circle object.ring place.radial"),
    ("place.overlaps", "scene.overlaps place.collisions scene.check"),
    ("light.add", "light.create light.new light.point light.area light.sun light.spot object.light_add add_light"),
    ("light.rig", "light.setup light.preset light.studio light.three_point lights.rig"),
    ("camera.add", "camera.create camera.new camera.set object.camera_add add_camera"),
    ("camera.frame", "camera.fit camera.view camera.frame_objects camera.zoom_to camera.frame_selected"),
    ("camera.active", "camera.set_active camera.select camera.use camera.activate camera.cut"),
    ("camera.focus", "camera.dof camera.depth_of_field"),
    ("world.set", "world.sky world.background world.color world.hdri world.environment world.fog scene.background scene.world"),
    ("scene.set", "scene.settings scene.frame scene.update scene.frames scene.frame_range scene.set_frame"),
    ("scene.info", "scene.list scene.objects object.list scene.get scene.describe scene.show info"),
    ("scene.clear", "scene.reset scene.empty scene.delete_all object.delete_all clear"),
    ("material.add", "material.create material.new material.make add_material create_material"),
    ("material.assign", "material.apply material.use object.material object.set_material object.assign_material"),
    ("material.set", "material.edit material.update material.modify material.change"),
    ("material.presets", "material.list_presets material.list"),
    ("material.toon", "material.anime material.cel"),
    ("render.image", "render.still render.render render.picture render.frame render"),
    ("render.settings", "render.set render.config scene.render"),
    ("film.render", "film.export film.make render.animation render.video render.film film video.render"),
    ("anim.key", "anim.keyframe anim.keyframe_insert anim.add anim.insert keyframe.insert keyframe.add animation.key animation.keyframe object.keyframe object.keyframe_insert"),
    ("anim.keys", "anim.keyframes animation.keys"),
    ("text.add", "text.create text.new object.text_add"),
    ("curve.add", "curve.create curve.new"),
    ("modifier.add", "modifier.new modifier.create object.modifier_add"),
    ("mesh.boolean", "modifier.boolean object.boolean boolean"),
    ("mesh.create", "mesh.new mesh.from_pydata mesh.from_data"),
    ("mesh.info", "mesh.get"),
    ("collection.add", "collection.create collection.new"),
    ("collection.instance", "collection.place collection.copy object.collection_instance_add"),
    ("file.new", "file.create new wm.read_homefile"),
    ("file.open", "file.load open load wm.open_mainfile"),
    ("file.save", "file.write save wm.save_as_mainfile wm.save_mainfile file.save_as scene.save"),
    ("file.import", "file.load_model import import_model"),
    ("file.export", "export file.export_glb file.export_gltf export_scene.gltf"),
    ("edit.undo", "undo ed.undo"),
    ("edit.redo", "redo ed.redo"),
    ("prop.set", "property.set prop.write data.set"),
    ("prop.get", "property.get prop.read data.get"),
    ("rigidbody.add", "physics.rigidbody physics.add rigidbody.object_add rigid_body.add"),
    ("sim.bake", "physics.bake simulation.bake"),
    ("armature.add", "armature.create rig.add skeleton.add"),
];

/// The operator that is meant, and a remark when the name was not exact. `extra` are parameters that
/// follow from the name ("mesh.primitive_cube_add").
pub fn operator(name: &str) -> Result<(&'static OpDef, Option<String>, Option<(&'static str, String)>)> {
    let r = registry();
    if let Ok(d) = r.get(name) {
        return Ok((d, None, None));
    }
    let plain = name.trim().trim_start_matches("bpy.").trim_start_matches("ops.").trim_start_matches("genga.").trim_end_matches("()").to_lowercase().replace(['/', ':', '-', ' '], ".");
    let note = |to: &str| Some(format!("\"{name}\" is called {to} here"));
    let mut tries = vec![plain.clone()];
    // object_add, objects.add
    tries.extend(plain.split_once('_').map(|(a, b)| format!("{a}.{b}")));
    tries.extend(plain.split_once('.').map(|(a, b)| format!("{}.{b}", a.trim_end_matches('s'))));
    for t in &tries {
        if let Ok(d) = r.get(t) {
            return Ok((d, note(d.name), None));
        }
        if let Some((to, _)) = OPS.iter().find(|(_, from)| from.split(' ').any(|f| f == t)) {
            if let Ok(d) = r.get(to) {
                return Ok((d, note(d.name), None));
            }
        }
    }
    if let Some(shape) = plain.strip_prefix("mesh.primitive_").and_then(|s| s.strip_suffix("_add")) {
        return Ok((r.get("object.add")?, Some(format!("\"{name}\" is object.add {{\"type\": \"{shape}\"}} here")), Some(("type", shape.trim_start_matches("uv_").to_string()))));
    }
    if let Some((to, _)) = OPS.iter().find(|(to, from)| *to == plain || from.split(' ').any(|f| tries.iter().any(|t| t == f))) {
        return Err(Error::unsupported(format!("the operator {to} is not part of this version of Genga")));
    }
    // add_cube, cube.create, "add a sphere"
    let words: Vec<&str> = plain.split(['.', '_', ' ']).collect();
    if words.iter().any(|w| ["add", "create", "new", "make", "insert"].contains(w)) {
        if let Some(shape) = words.iter().find(|w| ["cube", "box", "sphere", "ball", "cylinder", "cone", "pyramid", "prism", "torus", "plane", "circle", "grid", "capsule", "monkey", "empty", "sun", "spot"].contains(w)) {
            return Ok((r.get("object.add")?, Some(format!("\"{name}\" is object.add {{\"type\": \"{shape}\"}} here")), Some(("type", shape.to_string()))));
        }
    }
    // the domain's own operators say most about what there is
    let e = r.get(name).err().unwrap();
    let domain = plain.split('.').next().unwrap_or("").to_string();
    let own: Vec<&str> = r.iter().map(|d| d.name).filter(|n| n.split('.').next() == Some(&domain)).collect();
    if own.is_empty() {
        let close = closest_word(&plain);
        return Err(Error::invalid(format!("there is no operator \"{name}\"{close}; genga_help {{\"query\": \"what you want to do\"}} finds the right one")));
    }
    Err(match e {
        Error::NotFound { .. } => Error::invalid(format!("there is no operator \"{name}\"{}; {domain} has: {}", closest_word(&plain), own.iter().map(|n| &n[domain.len() + 1..]).collect::<Vec<_>>().join(", "))),
        e => e,
    })
}
fn closest_word(plain: &str) -> String {
    match error::closest(plain, registry().iter().map(|d| d.name)) {
        Some(c) => format!(", did you mean {c}?"),
        None => String::new(),
    }
}

/// Other names for parameters: used only when the operator does not know the name itself but knows
/// the one it stands for.
const PARAMS: &[(&str, &[&str])] = &[
    ("position", &["location", "at"]),
    ("pos", &["location"]),
    ("loc", &["location"]),
    ("translation", &["location", "move"]),
    ("translate", &["move"]),
    ("offset", &["move"]),
    ("delta", &["move"]),
    ("origin", &["location"]),
    ("point", &["location"]),
    ("rot", &["rotation"]),
    ("rotation_degrees", &["rotation"]),
    ("euler", &["rotation"]),
    ("angles", &["rotation"]),
    ("dimensions", &["size"]),
    ("dims", &["size"]),
    ("extent", &["size"]),
    ("object", &["objects", "name", "a"]),
    ("object_name", &["object", "objects", "name"]),
    ("objects", &["object"]),
    ("names", &["objects"]),
    ("name", &["objects", "object", "material", "collection", "camera"]),
    ("target_object", &["target"]),
    ("look_at", &["target"]),
    ("to", &["target", "onto"]),
    ("on", &["target"]),
    ("onto", &["target"]),
    ("around", &["center"]),
    ("centre", &["center"]),
    ("colour", &["color"]),
    ("base_color", &["color"]),
    ("diffuse_color", &["color"]),
    ("rgb", &["color"]),
    ("mat", &["material"]),
    ("material_name", &["material", "name"]),
    ("kind", &["type"]),
    ("shape", &["type"]),
    ("primitive", &["type"]),
    ("primitive_type", &["type"]),
    ("light_type", &["type"]),
    ("object_type", &["type"]),
    ("power", &["energy"]),
    ("intensity", &["energy", "strength"]),
    ("brightness", &["energy", "strength"]),
    ("strength", &["energy"]),
    ("watts", &["energy"]),
    ("focal_length", &["lens"]),
    ("focus", &["target"]),
    ("file", &["path"]),
    ("filename", &["path"]),
    ("filepath", &["path"]),
    ("file_path", &["path"]),
    ("output", &["path"]),
    ("start", &["frame_start"]),
    ("end", &["frame_end"]),
    ("start_frame", &["frame_start"]),
    ("end_frame", &["frame_end"]),
    ("frame_current", &["frame"]),
    ("frame_rate", &["fps"]),
    ("resolution_x", &["width"]),
    ("resolution_y", &["height"]),
    ("body", &["text"]),
    ("content", &["text"]),
    ("number", &["count"]),
    ("copies", &["count"]),
    ("amount", &["count", "strength"]),
    ("n", &["count"]),
    ("distance", &["gap", "offset"]),
    ("style", &["preset"]),
    ("rig", &["preset"]),
    ("shade_smooth", &["smooth"]),
    ("steps", &["count"]),
    ("property", &["path"]),
    ("data_path", &["path"]),
];

/// Repair what can be repaired without guessing.
pub fn params(def: &OpDef, v: Value, notes: &mut Vec<String>) -> Value {
    let Value::Object(mut given) = v else { return v };
    if def.name == "object.add" {
        shape(&mut given);
    }
    let schema = &def.schema["properties"];
    let known = |k: &str| schema.get(k).is_some();
    let mut out = serde_json::Map::new();
    let mut later = vec![];
    for (k, v) in given {
        if known(&k) || def.params().is_empty() { out.insert(k, v) } else { later.push((k, v)); None };
    }
    for (k, v) in later {
        let snake: String = k.chars().flat_map(|c| if c.is_uppercase() { vec!['_', c.to_ascii_lowercase()] } else if c == '-' || c == ' ' { vec!['_'] } else { vec![c] }).collect();
        let snake = snake.trim_start_matches('_');
        let free = |n: &&str| known(n) && !out.contains_key(*n);
        let to = Some(snake).filter(free).or_else(|| PARAMS.iter().find(|p| p.0 == snake).and_then(|p| p.1.iter().copied().find(free)));
        match to {
            Some(t) => {
                notes.push(format!("{}: \"{k}\" is called \"{t}\"", def.name));
                out.insert(t.into(), v);
            }
            // the operator's own message lists what there is
            None => {
                out.insert(k, v);
            }
        }
    }
    for (k, v) in out.iter_mut() {
        if let Some(s) = schema.get(k) {
            if let Some(better) = coerce(s, v) {
                *v = better;
            }
        }
    }
    Value::Object(out)
}
/// Other names of shapes for `object.add`, and settings of the shape beside the others.
fn shape(o: &mut serde_json::Map<String, Value>) {
    const NAMES: &[(&str, &str)] = &[
        ("box", "cube"), ("block", "cube"), ("ball", "sphere"), ("uvsphere", "sphere"), ("icosphere", "ico_sphere"), ("roundedbox", "rounded_box"), ("rounded_cube", "rounded_box"),
        ("gable", "prism"), ("wedge", "prism"), ("gable_roof", "prism"), ("tube", "cylinder"), ("disc", "cylinder"), ("disk", "cylinder"), ("donut", "torus"), ("ring", "torus"), ("suzanne", "monkey"), ("ground", "plane"), ("quad", "plane"),
        ("bulb", "point"), ("sunlight", "sun"), ("spotlight", "spot"),
    ];
    let mut inner = o.get("params").and_then(|p| p.as_object()).cloned().unwrap_or_default();
    let before = inner.len();
    if let Some(n) = o.get("type").and_then(|t| t.as_str()).and_then(|t| NAMES.iter().find(|n| n.0 == t.to_lowercase())) {
        o.insert("type".into(), json!(n.1));
    }
    for k in ["vertices", "segments", "rings", "ring_count", "radius", "radius1", "radius2", "depth", "major_radius", "minor_radius", "major_segments", "minor_segments", "subdivisions", "bevel", "fill"] {
        if let Some(v) = o.shift_remove(k) {
            inner.insert(k.into(), v);
        }
    }
    if o.get("type").is_some_and(|t| t == "cone") {
        if let Some(r) = inner.shift_remove("radius") {
            inner.insert("radius1".into(), r);
        }
    }
    if inner.len() > before {
        o.insert("params".into(), Value::Object(inner));
    }
}
/// The same value in the type that is wanted.
fn coerce(s: &Value, v: &Value) -> Option<Value> {
    if fits(s, v) {
        return None;
    }
    let candidate = match v {
        // "[1, 2, 3]", "5", "true"
        Value::String(t) => serde_json::from_str(t.trim()).ok(),
        Value::Object(o) => [["x", "y", "z"], ["r", "g", "b"]].iter().find(|k| o.len() == 3 && k.iter().all(|k| o.contains_key(*k))).map(|k| json!([o[k[0]], o[k[1]], o[k[2]]])),
        Value::Array(a) if a.len() == 1 => Some(a[0].clone()),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 && fits(s, &json!(f as i64)) => Some(json!(f as i64)),
            _ => Some(json!(n.to_string())),
        },
        _ => None,
    };
    if let Some(c) = candidate.filter(|c| fits(s, c)) {
        return Some(c);
    }
    // one by one inside a list, and one thing where a list is wanted: [1.0, "2"], 3.0
    let list: Vec<Value> = v.as_array().cloned().unwrap_or_else(|| vec![v.clone()]);
    let list = json!(list.iter().map(|v| coerce(&s["items"], v).unwrap_or_else(|| v.clone())).collect::<Vec<_>>());
    (!s["items"].is_null() && fits(s, &list)).then_some(list)
}

/// One step of `genga_run`, however it was written: {"op": "object.add", "type": "cube"},
/// {"op": .., "params": {..}}, {"object.add": {..}} or ["object.add", {..}].
pub fn step(v: &Value) -> Result<(String, Value)> {
    let bad = || Error::invalid(format!("a step looks like {{\"op\": \"object.add\", \"type\": \"cube\", \"size\": 1}}, not {}", { let t = file::compact(v); if t.len() > 120 { format!("{}...", t.chars().take(117).collect::<String>()) } else { t } }));
    match v {
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(v @ (Value::Object(_) | Value::Array(_))) => step(&v),
            _ if s.split('.').count() == 2 && !s.contains(' ') => Ok((s.clone(), json!({}))),
            _ => Err(bad()),
        },
        Value::Array(a) => match &a[..] {
            [Value::String(op)] => Ok((op.clone(), json!({}))),
            [Value::String(op), p @ Value::Object(_)] => Ok((op.clone(), p.clone())),
            _ => Err(bad()),
        },
        Value::Object(o) => {
            let key = ["op", "operator", "tool", "name", "action"].into_iter().find(|k| o.get(*k).and_then(|v| v.as_str()).is_some_and(|s| *k == "op" || *k == "operator" || s.contains('.') && operator(s).is_ok()));
            let Some(key) = key else {
                return match o.iter().next() {
                    Some((op, p @ Value::Object(_))) if o.len() == 1 => Ok((op.clone(), p.clone())),
                    _ => Err(bad()),
                };
            };
            let op = o[key].as_str().unwrap().to_string();
            let mut rest = o.clone();
            rest.shift_remove(key);
            for note in ["comment", "note", "why"] {
                if operator(&op).is_ok_and(|d| d.0.schema["properties"].get(note).is_none()) {
                    rest.shift_remove(note);
                }
            }
            for wrap in ["params", "parameters", "arguments", "args"] {
                if rest.len() != 1 {
                    break;
                }
                match rest.get(wrap) {
                    Some(p @ Value::Object(_)) => return Ok((op, p.clone())),
                    Some(Value::String(s)) if s.trim_start().starts_with('{') => return Ok((op.clone(), serde_json::from_str(s).map_err(|e| Error::invalid(format!("{op}: params is not valid JSON: {e}")))?)),
                    Some(Value::Null) => return Ok((op, json!({}))),
                    _ => {}
                }
            }
            Ok((op, Value::Object(rest)))
        }
        _ => Err(bad()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn many_ways_to_write_a_step() {
        let want = ("object.add".to_string(), json!({ "type": "cube" }));
        for v in [
            json!({ "op": "object.add", "type": "cube" }),
            json!({ "op": "object.add", "params": { "type": "cube" } }),
            json!({ "op": "object.add", "params": "{\"type\": \"cube\"}" }),
            json!({ "object.add": { "type": "cube" } }),
            json!(["object.add", { "type": "cube" }]),
            json!("{\"op\": \"object.add\", \"type\": \"cube\"}"),
            json!({ "op": "object.add", "type": "cube", "comment": "the table" }),
        ] {
            assert_eq!(step(&v).unwrap(), want, "{v}");
        }
        // `params` is also a parameter of object.add
        assert_eq!(step(&json!({ "op": "object.add", "type": "torus", "params": { "major_segments": 8 } })).unwrap().1["params"]["major_segments"], 8);
        assert!(step(&json!(5)).unwrap_err().to_string().contains("looks like"));
    }
    #[test]
    fn names_from_elsewhere() {
        for (n, want) in [("object.create", "object.add"), ("bpy.ops.object.delete", "object.delete"), ("object_add", "object.add"), ("objects.add", "object.add"), ("Object.Add", "object.add"), ("camera.look_at", "place.look_at"), ("undo", "edit.undo")] {
            assert_eq!(operator(n).unwrap().0.name, want, "{n}");
        }
        assert_eq!(operator("bpy.ops.mesh.primitive_uv_sphere_add").unwrap().2, Some(("type", "sphere".into())));
        assert_eq!(operator("add_cube").unwrap().2, Some(("type", "cube".into())));
        let e = operator("light.ad").err().unwrap().to_string();
        assert!(e.contains("did you mean light.add") && e.contains("rig"), "{e}");
        assert!(operator("fluid.simulate").err().unwrap().to_string().contains("genga_help"));
    }
    #[test]
    fn other_parameter_names_and_types() {
        let d = registry().get("object.add").unwrap();
        let mut notes = vec![];
        let p = params(d, json!({ "shape": "cube", "position": { "x": 1, "y": 2, "z": 3 }, "size": "[1, 2, 3]", "smooth": "true", "name": 5 }), &mut notes);
        assert_eq!(p, json!({ "name": "5", "size": [1, 2, 3], "smooth": true, "type": "cube", "location": [1, 2, 3] }));
        assert_eq!(notes.len(), 2, "{notes:?}");
        let p = params(d, json!({ "type": "Box", "bevel": 2 }), &mut vec![]);
        assert_eq!(p, json!({ "type": "cube", "params": { "bevel": 2 } }));
        // nothing is taken away from a parameter that is there
        let p = params(d, json!({ "type": "cube", "shape": "x" }), &mut notes);
        assert_eq!(p["shape"], "x");
        let d = registry().get("place.grid").unwrap();
        assert_eq!(params(d, json!({ "object": "A", "count": 3.0 }), &mut notes), json!({ "count": [3], "objects": "A" }));
    }
}
