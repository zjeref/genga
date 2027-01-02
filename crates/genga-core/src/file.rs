//! `.genga` files: JSON that people and agents can read, write and diff.
//!
//! ```json
//! {
//!   "genga": 1,
//!   "scene": {"camera": "Camera", "frame_end": 48},
//!   "objects": {"Ball": {"type": "MESH", "data": "Ball", "location": [0, 0, 1]}},
//!   "meshes": {"Ball": {"primitive": {"shape": "uv_sphere"}, "smooth": true, "materials": ["Red"]}},
//!   "materials": {"Red": {"principled": {"Base Color": "#cc2222", "Roughness": 0.3}}},
//!   "actions": {"Bounce": {"fcurves": [{"data_path": "location", "array_index": 2, "keys": [[1, 1], [12, 4], [24, 1]]}]}}
//! }
//! ```
//! Whatever equals its default is left out. Short forms that the loader expands:
//! * mesh `primitive` instead of geometry, `smooth`: true or an angle in degrees
//! * material `principled` / `toon` / `emission`, world `background`: just the changed inputs of a
//!   one-shader node tree
//! * node `inputs` list only changed values
//! * F-curve `keys`: `[frame, value]` or `[frame, value, "LINEAR"]`, with automatic handles
//! * arrays longer than 64 items are packed: `"z:<base64 of zlib of little-endian values>"`

use crate::*;
use serde::{Serialize, de::DeserializeOwned};
use std::{path::Path, sync::Arc};

pub const VERSION: u64 = 1;

/// A loaded file and anything suspicious in it (unknown fields, references to missing things).
pub struct Loaded {
    pub doc: Doc,
    pub warnings: Vec<String>,
}

pub fn load(path: impl AsRef<Path>) -> Result<Loaded> {
    let path = path.as_ref();
    let text = std::fs::read_to_string(path).map_err(|e| Error::io(path, e))?;
    let mut l = from_str(&text).map_err(|e| Error::io(path, e))?;
    l.doc.path = Some(path.to_path_buf());
    Ok(l)
}

/// Write next to the target, then move into place: a crash never leaves half a file.
pub fn save(doc: &Doc, path: impl AsRef<Path>) -> Result<()> {
    let path = path.as_ref();
    let text = to_string(doc)?;
    let tmp = path.with_extension(format!("genga.tmp{}", std::process::id()));
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
    }
    std::fs::write(&tmp, text).map_err(|e| Error::io(&tmp, e))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        Error::io(path, e)
    })
}

pub fn from_str(text: &str) -> Result<Loaded> {
    let root: Value = serde_json::from_str(text).map_err(|e| Error::invalid(format!("not valid JSON: {e}")))?;
    from_value(root)
}

pub fn from_value(root: Value) -> Result<Loaded> {
    let Value::Object(root) = root else { return Err(Error::invalid("a .genga file is a JSON object")) };
    match root.get("genga").and_then(|v| v.as_u64()) {
        Some(v) if v <= VERSION => {}
        Some(v) => return Err(Error::unsupported(format!("file version {v}; this Genga reads up to {VERSION}"))),
        None => return Err(Error::invalid("not a .genga file: the \"genga\": 1 marker is missing")),
    }
    let mut doc = Doc::default();
    let mut warnings = vec![];
    let mut past = None;
    for (section, v) in root {
        if section == "genga" {
            continue;
        }
        if section == "history" {
            past = Some(v);
            continue;
        }
        if section == "scene" {
            let mut s: Scene = parse(v, "scene", &mut warnings, expand_scene)?;
            for st in &mut s.strips {
                if st.name.is_empty() {
                    st.name = "Strip".into();
                }
            }
            doc.scene = Arc::new(s);
            continue;
        }
        let kind = Kind::ALL.iter().copied().find(|k| k.plural() == section).ok_or_else(|| Error::not_found("section", &section, Kind::ALL.iter().map(|k| k.plural()).chain(["scene"])))?;
        let Value::Object(blocks) = v else { return Err(Error::invalid(format!("\"{section}\" must be an object: name -> data"))) };
        for (name, v) in blocks {
            let at = format!("{section}.{name}");
            let w = &mut warnings;
            match kind {
                Kind::Object => {
                    let mut o: Object = parse(v, &at, w, |_| Ok(()))?;
                    for m in o.modifiers.iter_mut().filter(|m| m.name.is_empty()) {
                        m.name = m.kind.label().into();
                    }
                    for c in o.constraints.iter_mut().chain(o.pose.bones.values_mut().flat_map(|b| &mut b.constraints)).filter(|c| c.name.is_empty()) {
                        c.name = c.kind.label().into();
                    }
                    doc.objects.insert(name, Arc::new(o));
                }
                Kind::Mesh => {
                    let m = load_mesh(v, &at, w)?;
                    doc.meshes.insert(name, Arc::new(m));
                }
                Kind::Curve => ins(&mut doc.curves, name, parse(v, &at, w, |_| Ok(()))?),
                Kind::Text => ins(&mut doc.texts, name, parse(v, &at, w, |_| Ok(()))?),
                Kind::Light => ins(&mut doc.lights, name, parse(v, &at, w, colors)?),
                Kind::Camera => ins(&mut doc.cameras, name, parse(v, &at, w, |_| Ok(()))?),
                Kind::Armature => ins(&mut doc.armatures, name, parse(v, &at, w, |_| Ok(()))?),
                Kind::Material => ins(&mut doc.materials, name, parse(v, &at, w, expand_material)?),
                Kind::NodeGroup => ins(&mut doc.node_groups, name, parse(v, &at, w, |v| expand_tree(v.get_mut("node_tree")))?),
                Kind::World => ins(&mut doc.worlds, name, parse(v, &at, w, expand_world)?),
                Kind::Image => ins(&mut doc.images, name, parse(v, &at, w, |_| Ok(()))?),
                Kind::Sound => ins(&mut doc.sounds, name, parse(v, &at, w, |_| Ok(()))?),
                Kind::Action => {
                    let compact = compact_curves(&v);
                    let mut a: Action = parse(v, &at, w, expand_action)?;
                    for (i, c) in a.fcurves.iter_mut().enumerate() {
                        c.keyframes.sort_by(|a, b| a.frame.total_cmp(&b.frame));
                        if compact.contains(&i) {
                            c.update_handles();
                        }
                    }
                    ins(&mut doc.actions, name, a);
                }
                Kind::Collection => ins(&mut doc.collections, name, parse(v, &at, w, |_| Ok(()))?),
                Kind::Scene => unreachable!(),
            }
        }
    }
    for (k, n) in doc.broken_refs() {
        warnings.push(format!("something refers to {} \"{n}\", which is not in the file", k.label()));
    }
    if let Some(v) = past {
        match history::from_value(v, &doc) {
            Ok(h) => doc.history = Arc::new(h),
            Err(e) => warnings.push(format!("the history in this file cannot be read and was left out: {e}")),
        }
    }
    Ok(Loaded { doc, warnings })
}
fn ins<T>(m: &mut IndexMap<String, Arc<T>>, name: String, v: T) {
    m.insert(name, Arc::new(v));
}

/// Deserialise one datablock with a useful location in errors, and collect unknown fields.
fn parse<T: DeserializeOwned + Serialize>(mut v: Value, at: &str, warnings: &mut Vec<String>, expand: impl FnOnce(&mut Value) -> Result<()>) -> Result<T> {
    let ctx = |e: String| Error::invalid(format!("{at}: {e}"));
    expand(&mut v).map_err(|e| ctx(e.to_string()))?;
    let t: T = serde_json::from_value(v.clone()).map_err(|e| ctx(e.to_string()))?;
    unknown(&v, &serde_json::to_value(&t)?, at, warnings);
    Ok(t)
}
fn unknown(given: &Value, known: &Value, at: &str, out: &mut Vec<String>) {
    match (given, known) {
        (Value::Object(g), Value::Object(k)) => {
            for (key, v) in g {
                match k.get(key) {
                    Some(kv) => unknown(v, kv, &format!("{at}.{key}"), out),
                    None => {
                        let hint = error::closest(key, k.keys().map(|s| &**s)).map(|c| format!("; did you mean \"{c}\"?")).unwrap_or_default();
                        out.push(format!("{at}: unknown field \"{key}\" ignored{hint}"));
                    }
                }
            }
        }
        (Value::Array(g), Value::Array(k)) if g.len() == k.len() && g.first().is_some_and(|x| x.is_object()) => {
            for (i, (a, b)) in g.iter().zip(k).enumerate() {
                unknown(a, b, &format!("{at}[{i}]"), out);
            }
        }
        _ => {}
    }
}

fn load_mesh(mut v: Value, at: &str, warnings: &mut Vec<String>) -> Result<Mesh> {
    let ctx = |e: String| Error::invalid(format!("{at}: {e}"));
    let Value::Object(o) = &mut v else { return Err(ctx("expected an object".into())) };
    let smooth = o.shift_remove("smooth");
    // simplest hand-written form: vertices + faces
    let verts = o.shift_remove("vertices");
    let faces = o.shift_remove("faces");
    let known = serde_json::to_value(Mesh::default())?;
    for k in o.keys().filter(|k| known.get(&**k).is_none()) {
        warnings.push(format!("{at}: unknown field \"{k}\" ignored"));
    }
    let given: Mesh = serde_json::from_value(v).map_err(|e| ctx(e.to_string()))?;
    let mut m = if let Some(p) = &given.primitive {
        let b = p.build();
        Mesh {
            primitive: b.primitive, positions: b.positions, edges: b.edges, face_offsets: b.face_offsets, corner_verts: b.corner_verts, corner_edges: b.corner_edges,
            uv_maps: if given.uv_maps.is_empty() { b.uv_maps } else { given.uv_maps.clone() },
            face_smooth: if given.face_smooth.is_empty() { b.face_smooth } else { given.face_smooth.clone() },
            ..given
        }
    } else if let Some(p) = verts {
        let p: Vec<Vec3> = serde_json::from_value(p).map_err(|e| ctx(format!("vertices: {e}")))?;
        let f: Vec<Vec<u32>> = faces.map(serde_json::from_value).transpose().map_err(|e| ctx(format!("faces: {e}")))?.unwrap_or_default();
        let b = Mesh::from_polygons(p, &f, &given.edges).map_err(|e| ctx(e.to_string()))?;
        Mesh { positions: b.positions, edges: b.edges, face_offsets: b.face_offsets, corner_verts: b.corner_verts, corner_edges: b.corner_edges, ..given }
    } else {
        given
    };
    if m.corner_edges.len() != m.corner_count() {
        m.rebuild_edges();
    }
    match smooth {
        None => {}
        Some(Value::Bool(b)) => m.set_smooth(b),
        Some(Value::Number(n)) => m.set_smooth_by_angle((n.as_f64().unwrap_or(30.0) as f32).to_radians()),
        Some(o) => return Err(ctx(format!("smooth is true, false or an angle in degrees, not {o}"))),
    }
    m.validate().map_err(|e| ctx(e.to_string()))?;
    Ok(m)
}

fn colors(v: &mut Value) -> Result<()> {
    if let Some(c) = v.get_mut("color").filter(|c| c.is_string()) {
        *c = json!(color::parse_color(c)?[..3]);
    }
    Ok(())
}
fn expand_scene(v: &mut Value) -> Result<()> {
    if let Some(Value::Object(l)) = v.get_mut("line") {
        if let Some(c) = l.get_mut("color").filter(|c| c.is_string()) {
            *c = json!(color::parse_color(c)?);
        }
    }
    for s in v.get_mut("strips").and_then(|s| s.as_array_mut()).into_iter().flatten() {
        for k in ["color", "outline_color", "box_color"] {
            if let Some(c) = s.get_mut(k).filter(|c| c.is_string()) {
                *c = json!(color::parse_color(c)?);
            }
        }
    }
    Ok(())
}
/// (short name, node type, output socket)
const SHORT: [(&str, &str, &str); 3] = [("principled", "ShaderNodeBsdfPrincipled", "BSDF"), ("toon", "GengaToon", "BSDF"), ("emission", "ShaderNodeEmission", "Emission")];

fn one_shader(node: &str, socket: &str, output: &str, inputs: Value) -> Result<Value> {
    let mut t = NodeTree::default();
    let mut n = Node::new(node)?.at(10.0, 300.0);
    let Value::Object(inputs) = inputs else { return Err(Error::invalid("expected {\"Input name\": value}")) };
    for (k, v) in &inputs {
        n.set_input(k, v)?;
    }
    let s = t.add(n);
    let o = t.add(Node::new(output)?.at(300.0, 300.0));
    t.link(&s, socket, &o, "Surface")?;
    Ok(serde_json::to_value(t)?)
}
fn expand_material(v: &mut Value) -> Result<()> {
    let Value::Object(m) = v else { return Ok(()) };
    for (short, node, socket) in SHORT {
        if let Some(inputs) = m.shift_remove(short) {
            m.insert("node_tree".into(), one_shader(node, socket, "ShaderNodeOutputMaterial", inputs)?);
            return Ok(());
        }
    }
    expand_tree(m.get_mut("node_tree"))
}
fn expand_world(v: &mut Value) -> Result<()> {
    let Value::Object(m) = v else { return Ok(()) };
    if let Some(inputs) = m.shift_remove("background") {
        m.insert("node_tree".into(), one_shader("ShaderNodeBackground", "Background", "ShaderNodeOutputWorld", inputs)?);
        return Ok(());
    }
    expand_tree(m.get_mut("node_tree"))
}
/// Fill in unmentioned inputs and properties, check names, accept colours as text.
fn expand_tree(t: Option<&mut Value>) -> Result<()> {
    let Some(Value::Object(nodes)) = t.and_then(|t| t.get_mut("nodes")) else { return Ok(()) };
    for (name, v) in nodes.iter_mut() {
        let ctx = |e: Error| Error::invalid(format!("node \"{name}\": {e}"));
        let ty = v.get("type").and_then(|t| t.as_str()).ok_or_else(|| Error::invalid(format!("node \"{name}\" has no \"type\"")))?.to_string();
        let mut n = Node::new(&ty).map_err(ctx)?;
        let group = n.def().category == "group";
        for (k, x) in v.get("inputs").and_then(|i| i.as_object()).into_iter().flatten() {
            if group {
                n.inputs.insert(k.clone(), serde_json::from_value(x.clone())?);
            } else {
                n.set_input(k, x).map_err(ctx)?;
            }
        }
        for (k, x) in v.get("props").and_then(|i| i.as_object()).into_iter().flatten() {
            n.set_prop(k, x).map_err(ctx)?;
        }
        for (k, x) in v.get("outputs").and_then(|i| i.as_object()).into_iter().flatten() {
            let kind = n.def().output(k).map(|s| s.kind).ok_or_else(|| ctx(Error::not_found("output", k, n.def().outputs.iter().map(|s| &*s.name))))?;
            n.outputs.insert(k.clone(), SocketValue::coerce(x, kind).map_err(ctx)?);
        }
        let full = serde_json::to_value(&n)?;
        let Value::Object(o) = v else { continue };
        for k in ["inputs", "props", "outputs", "type"] {
            o.insert(k.into(), full[k].clone());
        }
    }
    Ok(())
}
/// Which curves use the short `keys` form.
fn compact_curves(v: &Value) -> Vec<usize> {
    v.get("fcurves").and_then(|f| f.as_array()).map_or(vec![], |f| f.iter().enumerate().filter(|(_, c)| c.get("keys").is_some()).map(|(i, _)| i).collect())
}
fn expand_action(v: &mut Value) -> Result<()> {
    for c in v.get_mut("fcurves").and_then(|f| f.as_array_mut()).into_iter().flatten() {
        let Value::Object(c) = c else { continue };
        let all = c.shift_remove("interpolation");
        let Some(keys) = c.shift_remove("keys") else { continue };
        let mut out = vec![];
        for k in keys.as_array().ok_or_else(|| Error::invalid("keys is a list of [frame, value]"))? {
            let (Some(f), Some(x)) = (k.get(0).and_then(|x| x.as_f64()), k.get(1).and_then(|x| x.as_f64())) else {
                return Err(Error::invalid(format!("a key is [frame, value] or [frame, value, \"LINEAR\"], not {k}")));
            };
            let mut key = serde_json::to_value(Keyframe::new(f as f32, x as f32))?;
            if let Some(i) = k.get(2).or(all.as_ref()) {
                key["interpolation"] = i.clone();
            }
            out.push(key);
        }
        c.insert("keyframes".into(), Value::Array(out));
    }
    Ok(())
}

// ---------------------------------------------------------------- saving

pub fn to_string(doc: &Doc) -> Result<String> {
    Ok(pretty(&to_value(doc)?) + "\n")
}

/// The file as JSON, with defaults left out and short forms applied.
pub fn to_value(doc: &Doc) -> Result<Value> {
    let mut root = serde_json::Map::new();
    root.insert("genga".into(), json!(VERSION));
    root.insert("scene".into(), block(doc, Kind::Scene, "")?);
    for kind in Kind::ALL {
        let mut out = serde_json::Map::new();
        for name in doc.names(*kind) {
            out.insert(name.into(), block(doc, *kind, name)?);
        }
        if !out.is_empty() {
            root.insert(kind.plural().into(), Value::Object(out));
        }
    }
    if let Some(h) = history::to_value(doc)? {
        root.insert("history".into(), h);
    }
    Ok(Value::Object(root))
}

/// One datablock as it is written in files: only what differs from the defaults.
pub fn block(doc: &Doc, kind: Kind, name: &str) -> Result<Value> {
    Ok(match kind {
        Kind::Object => {
            let o = doc.object(name)?;
            let mut v = pruned(&**o)?;
            v = with_first(v, "type", json!(o.data.type_name()));
            each(&mut v, "modifiers", |m| {
                minimise::<Modifier>(m);
                clay_shapes(m);
                drop_label(m, |m: &Modifier| m.kind.label());
            });
            let cons = |c: &mut Value| {
                minimise::<Constraint>(c);
                drop_label(c, |c: &Constraint| c.kind.label());
            };
            each(&mut v, "constraints", cons);
            each(&mut v, "particle_systems", prune_to::<ParticleSystem>);
            for (k, f) in [("rigid_body", prune_to::<RigidBody> as fn(&mut Value)), ("force_field", prune_to::<ForceField>)] {
                if let Some(x) = v.get_mut(k).filter(|x| x.is_object()) {
                    f(x);
                }
            }
            if let Some(Value::Object(b)) = v.get_mut("pose").and_then(|p| p.get_mut("bones")) {
                for b in b.values_mut() {
                    prune_to::<PoseBone>(b);
                    each(b, "constraints", cons);
                }
            }
            anim(&mut v);
            v
        }
        Kind::Mesh => save_mesh(doc.mesh(name)?)?,
        Kind::Curve => {
            let mut v = pruned(&**doc.curve(name)?)?;
            each(&mut v, "splines", |s| {
                prune_to::<Spline>(s);
                each(s, "points", prune_to::<CurvePoint>);
            });
            anim(&mut v);
            v
        }
        Kind::Armature => {
            let mut v = pruned(&**doc.armature(name)?)?;
            for (k, f) in [("bones", prune_to::<Bone> as fn(&mut Value)), ("expressions", prune_to::<Expression>)] {
                if let Some(Value::Object(m)) = v.get_mut(k) {
                    m.values_mut().for_each(f);
                }
            }
            each(&mut v, "springs", prune_to::<SpringChain>);
            v
        }
        Kind::Material => {
            let m = doc.material(name)?;
            let mut v = pruned(&**m)?;
            let o = v.as_object_mut().unwrap();
            if let Some((short, inputs)) = shorten(&m.node_tree, "ShaderNodeOutputMaterial") {
                o.shift_remove("node_tree");
                o.shift_insert(0, short.into(), inputs);
            } else {
                o.insert("node_tree".into(), save_tree(&m.node_tree)?);
            }
            anim(&mut v);
            v
        }
        Kind::World => {
            let w = doc.world(name)?;
            let mut v = pruned(&**w)?;
            let o = v.as_object_mut().unwrap();
            if let Some((_, inputs)) = shorten(&w.node_tree, "ShaderNodeOutputWorld") {
                o.shift_remove("node_tree");
                o.shift_insert(0, "background".into(), inputs);
            } else {
                o.insert("node_tree".into(), save_tree(&w.node_tree)?);
            }
            anim(&mut v);
            v
        }
        Kind::NodeGroup => {
            let g = doc.node_group(name)?;
            let mut v = serde_json::to_value(&**g)?;
            v["node_tree"] = save_tree(&g.node_tree)?;
            v
        }
        Kind::Action => save_action(doc.action(name)?)?,
        Kind::Text => { let mut v = pruned(&**doc.text(name)?)?; anim(&mut v); v }
        Kind::Light => { let l = doc.light(name)?; let mut v = with_first(pruned(&**l)?, "type", serde_json::to_value(l.kind)?); anim(&mut v); v }
        Kind::Camera => { let mut v = pruned(&**doc.camera(name)?)?; anim(&mut v); v }
        Kind::Image => pruned(&**doc.image(name)?)?,
        Kind::Sound => pruned(&**doc.sound(name)?)?,
        Kind::Collection => pruned(&**doc.collection(name)?)?,
        Kind::Scene => {
            let mut v = pruned(&*doc.scene)?;
            each(&mut v, "strips", minimise::<Strip>);
            anim(&mut v);
            v
        }
    })
}
/// A node tree in the form files use.
pub fn tree_to_value(t: &NodeTree) -> Result<Value> {
    save_tree(t)
}
/// Read a node tree in the form files use. Names of nodes, sockets and options are checked.
pub fn tree_from_value(mut v: Value) -> Result<NodeTree> {
    expand_tree(Some(&mut v))?;
    let t: NodeTree = serde_json::from_value(v)?;
    let mut out = NodeTree { nodes: t.nodes, links: vec![] };
    for l in &t.links {
        out.link(&l.from_node, &l.from_socket, &l.to_node, &l.to_socket)?;
    }
    Ok(out)
}

fn pruned<T: Serialize + Default>(t: &T) -> Result<Value> {
    let mut v = serde_json::to_value(t)?;
    prune(&mut v, &serde_json::to_value(T::default())?);
    Ok(v)
}
fn prune_to<T: Serialize + Default>(v: &mut Value) {
    if let Ok(d) = serde_json::to_value(T::default()) {
        prune(v, &d);
    }
}
/// Drop everything that equals the default, recursively.
fn prune(v: &mut Value, default: &Value) {
    let (Value::Object(m), Value::Object(d)) = (v, default) else { return };
    m.retain(|k, x| match d.get(k) {
        Some(y) if x == y => false,
        Some(y) => {
            prune(x, y);
            true
        }
        None => true,
    });
}
fn with_first(v: Value, key: &str, x: Value) -> Value {
    let Value::Object(mut m) = v else { return v };
    m.shift_remove(key);
    m.shift_insert(0, key.into(), x);
    Value::Object(m)
}
fn each(v: &mut Value, key: &str, f: impl Fn(&mut Value)) {
    if let Some(Value::Array(a)) = v.get_mut(key) {
        a.iter_mut().for_each(f);
    }
}
fn clay_shapes(v: &mut Value) {
    each(v, "shapes", |s| {
        clay_shapes(s);
        minimise::<ClayShape>(s);
        let Value::Object(m) = s else { return };
        // the shape itself first, it says what the rest is about
        if let Some(k) = m.shift_remove("shape") {
            m.shift_insert(0, "shape".into(), k);
        }
        if m.get("name").and_then(|n| n.as_str()) == Some("") {
            m.shift_remove("name");
        }
    });
}
/// Drop each key whose absence reads back as the same thing (tagged enums have per-variant defaults).
fn minimise<T: DeserializeOwned + PartialEq>(v: &mut Value) {
    let Ok(full) = serde_json::from_value::<T>(v.clone()) else { return };
    let Value::Object(m) = v else { return };
    for k in m.keys().cloned().collect::<Vec<_>>() {
        if k == "type" || k == "shape" {
            continue;
        }
        let mut less = m.clone();
        less.shift_remove(&k);
        if serde_json::from_value::<T>(Value::Object(less.clone())).is_ok_and(|x| x == full) {
            *m = less;
        }
    }
}
fn drop_label<T: DeserializeOwned>(v: &mut Value, label: impl Fn(&T) -> &'static str) {
    if let Ok(t) = serde_json::from_value::<T>(v.clone()) {
        if v.get("name").and_then(|n| n.as_str()) == Some(label(&t)) {
            v.as_object_mut().unwrap().shift_remove("name");
        }
    }
}
fn anim(v: &mut Value) {
    let Some(a) = v.get_mut("animation") else { return };
    each(a, "nla_tracks", |t| {
        prune_to::<NlaTrack>(t);
        each(t, "strips", prune_to::<NlaStrip>);
    });
    each(a, "drivers", |d| {
        prune_to::<Driver>(d);
        each(d, "variables", prune_to::<DriverVar>);
    });
}
fn save_mesh(m: &Mesh) -> Result<Value> {
    let mut c = m.clone();
    (c.vert_select, c.edge_select, c.face_select) = Default::default();
    let mut smooth = None;
    if let Some(p) = &m.primitive {
        // geometry comes back from the recipe
        let b = p.build();
        (c.positions, c.edges, c.face_offsets, c.corner_verts, c.corner_edges) = Default::default();
        if c.uv_maps == b.uv_maps {
            c.uv_maps.clear();
        }
        if c.face_smooth == b.face_smooth {
            c.face_smooth = Buf::new();
        } else if c.face_smooth.iter().all(|s| *s == 0) {
            smooth = Some(false);
        }
    }
    if c.face_count() > 0 || m.primitive.is_some() {
        if !c.face_smooth.is_empty() && c.face_smooth.iter().all(|s| *s == 1) {
            smooth = Some(true);
            c.face_smooth = Buf::new();
        }
    }
    c.corner_edges = if m.primitive.is_none() { c.corner_edges } else { Buf::new() };
    let mut v = pruned(&c)?;
    if let Some(s) = smooth {
        v["smooth"] = json!(s);
        v.as_object_mut().unwrap().shift_remove("face_smooth");
    }
    Ok(v)
}
/// `Some((short name, changed inputs))` when the tree is just one shader wired to the output.
fn shorten(t: &NodeTree, output: &str) -> Option<(&'static str, Value)> {
    if t.nodes.len() != 2 || t.links.len() != 1 {
        return None;
    }
    let (name, n) = t.nodes.get_index(0)?;
    let (out_name, out) = t.nodes.get_index(1)?;
    let (short, ty, socket) = if output == "ShaderNodeOutputWorld" { ("background", "ShaderNodeBackground", "Background") } else { *SHORT.iter().find(|s| s.1 == n.kind)? };
    let def = Node::new(ty).ok()?;
    let l = &t.links[0];
    let plain = n.kind == ty && *name == def.def().label && out.kind == output && *out_name == out.def().label && n.props == def.props && n.label.is_empty() && !n.mute && !out.mute && !n.hide && !out.hide && n.parent.is_none() && out.parent.is_none()
        && l.from_node == *name && l.from_socket == socket && l.to_node == *out_name && l.to_socket == "Surface" && out.inputs == Node::new(output).ok()?.inputs
        && n.location == [10.0, 300.0] && out.location == [300.0, 300.0];
    if !plain {
        return None;
    }
    Some((short, changed_inputs(n, &def)))
}
fn changed_inputs(n: &Node, def: &Node) -> Value {
    Value::Object(n.inputs.iter().filter(|(k, v)| def.inputs.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), serde_json::to_value(v).unwrap())).collect())
}
fn save_tree(t: &NodeTree) -> Result<Value> {
    let mut nodes = serde_json::Map::new();
    for (name, n) in &t.nodes {
        let def = Node::new(&n.kind)?;
        let mut v = json!({ "type": n.kind });
        let inputs = changed_inputs(n, &def);
        if inputs.as_object().is_some_and(|m| !m.is_empty()) {
            v["inputs"] = inputs;
        }
        let props: serde_json::Map<String, Value> = n.props.iter().filter(|(k, x)| def.props.get(*k) != Some(*x)).map(|(k, x)| (k.clone(), x.clone())).collect();
        if !props.is_empty() {
            v["props"] = Value::Object(props);
        }
        if n.outputs != def.outputs {
            v["outputs"] = serde_json::to_value(&n.outputs)?;
        }
        v["location"] = json!(n.location);
        if !n.label.is_empty() {
            v["label"] = json!(n.label);
        }
        if n.mute {
            v["mute"] = json!(true);
        }
        if n.hide {
            v["hide"] = json!(true);
        }
        if let Some(p) = &n.parent {
            v["parent"] = json!(p);
        }
        nodes.insert(name.clone(), v);
    }
    Ok(json!({ "nodes": nodes, "links": t.links }))
}
fn save_action(a: &Action) -> Result<Value> {
    let mut curves = vec![];
    for c in &a.fcurves {
        let mut v = serde_json::to_value(FCurve { keyframes: vec![], ..c.clone() })?;
        prune_to::<FCurve>(&mut v);
        let mut auto = c.clone();
        auto.update_handles();
        let simple = auto == *c && c.keyframes.iter().all(|k| k.easing == Easing::Auto && k.handle_left_type == HandleType::AutoClamped && k.handle_right_type == HandleType::AutoClamped);
        if simple {
            let first = c.keyframes.first().map(|k| k.interpolation).unwrap_or_default();
            let same = c.keyframes.iter().all(|k| k.interpolation == first);
            if same && first != Interpolation::Bezier {
                v["interpolation"] = json!(first);
            }
            let keys: Vec<Value> = c.keyframes.iter().map(|k| if same || k.interpolation == Interpolation::Bezier { json!([k.frame, k.value]) } else { json!([k.frame, k.value, k.interpolation]) }).collect();
            v["keys"] = json!(keys);
        } else {
            let mut keys = serde_json::to_value(&c.keyframes)?;
            keys.as_array_mut().unwrap().iter_mut().for_each(prune_to::<Keyframe>);
            v["keyframes"] = keys;
        }
        curves.push(v);
    }
    Ok(json!({ "fcurves": curves }))
}

// ---------------------------------------------------------------- text

/// JSON on one line, floats as short as they can be. Use this for anything a person or agent reads:
/// `serde_json` would print 0.1 as 0.10000000149011612.
pub fn compact(v: &Value) -> String {
    let mut s = String::new();
    write(v, &mut s, None);
    s
}
/// JSON with one item per line, but short lists and small objects kept on one line.
pub fn pretty(v: &Value) -> String {
    let mut s = String::new();
    write(v, &mut s, Some(0));
    s
}
const WIDTH: usize = 140;
fn write(v: &Value, out: &mut String, indent: Option<usize>) {
    use std::fmt::Write;
    match v {
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(0.0);
            if n.is_f64() {
                let s = f as f32;
                if f == f.trunc() && f.abs() < 1e7 {
                    let _ = write!(out, "{}", f as i64);
                } else if s as f64 == f {
                    let _ = write!(out, "{s}");
                } else {
                    let _ = write!(out, "{f}");
                }
            } else {
                let _ = write!(out, "{n}");
            }
        }
        Value::Array(a) => {
            if let Some(i) = indent {
                let line = compact(v);
                if line.len() + i > WIDTH && !a.iter().all(|x| x.is_number()) {
                    out.push('[');
                    for (k, x) in a.iter().enumerate() {
                        out.push_str(if k > 0 { ",\n" } else { "\n" });
                        out.extend(std::iter::repeat_n(' ', i + 2));
                        write(x, out, Some(i + 2));
                    }
                    out.push('\n');
                    out.extend(std::iter::repeat_n(' ', i));
                    out.push(']');
                } else {
                    out.push_str(&line);
                }
                return;
            }
            out.push('[');
            for (k, x) in a.iter().enumerate() {
                if k > 0 {
                    out.push_str(", ");
                }
                write(x, out, None);
            }
            out.push(']');
        }
        Value::Object(m) => {
            if let Some(i) = indent {
                let line = if i > 0 { compact(v) } else { String::new() };
                if i == 0 || line.len() + i > WIDTH {
                    if m.is_empty() {
                        out.push_str("{}");
                        return;
                    }
                    out.push('{');
                    for (k, (key, x)) in m.iter().enumerate() {
                        out.push_str(if k > 0 { ",\n" } else { "\n" });
                        out.extend(std::iter::repeat_n(' ', i + 2));
                        out.push_str(&Value::String(key.clone()).to_string());
                        out.push_str(": ");
                        write(x, out, Some(i + 2));
                    }
                    out.push('\n');
                    out.extend(std::iter::repeat_n(' ', i));
                    out.push('}');
                } else {
                    out.push_str(&line);
                }
                return;
            }
            out.push('{');
            for (k, (key, x)) in m.iter().enumerate() {
                if k > 0 {
                    out.push_str(", ");
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push_str(": ");
                write(x, out, None);
            }
            out.push('}');
        }
        o => out.push_str(&o.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn round_trip(d: &Doc) -> String {
        let s = to_string(d).unwrap();
        let l = from_str(&s).unwrap_or_else(|e| panic!("{e}\n{s}"));
        assert!(l.warnings.is_empty(), "{:?}\n{s}", l.warnings);
        for k in Kind::ALL.iter().chain(&[Kind::Scene]) {
            assert_eq!(d.names(*k), l.doc.names(*k));
            for n in d.names(*k) {
                let (a, b) = (d.to_value(*k, n).unwrap(), l.doc.to_value(*k, n).unwrap());
                assert_eq!(a, b, "{k:?} {n}\n{s}");
            }
        }
        s
    }
    #[test]
    fn startup_is_short_and_round_trips() {
        let s = round_trip(&Doc::startup());
        assert!(s.lines().count() < 40, "{s}");
        assert!(s.contains("\"primitive\": {\"shape\": \"cube\", \"size\": 2}"), "{s}");
        assert!(!s.contains("0.8000000"), "{s}");
    }
    #[test]
    fn everything_round_trips() {
        let mut d = Doc::startup();
        for (t, _) in ModifierKind::types() {
            d.object_mut("Cube").unwrap().modifiers.push(Modifier::new(ModifierKind::from_type(t).unwrap()));
        }
        for t in ConstraintKind::TYPES {
            d.object_mut("Light").unwrap().constraints.push(Constraint::new(ConstraintKind::from_type(t).unwrap()));
        }
        d.object_mut("Cube").unwrap().particle_systems.push(ParticleSystem { count: 7, ..Default::default() });
        d.object_mut("Cube").unwrap().rigid_body = Some(RigidBody { mass: 3.0, ..Default::default() });
        for p in Primitive::NAMES {
            let mut m = Primitive::from_name(p).unwrap().build();
            d.add_mesh(p, m.clone());
            m.set_smooth(true);
            d.add_mesh(p, m.clone());
            m.touch();
            d.add_mesh(p, m);
        }
        let mut mat = Material::simple([0.1, 0.2, 0.3], 1.0, 0.25);
        d.add_material("Metal", mat.clone());
        let n = mat.node_tree.add(Node::new("Noise Texture").unwrap().with("Scale", SocketValue::Float(12.0)));
        mat.node_tree.link(&n, "Fac", "Principled BSDF", "Roughness").unwrap();
        d.add_material("Noisy", mat);
        d.add_material("Toon", Material::toon([1.0, 0.5, 0.2], [0.5, 0.1, 0.2]));
        d.key(Kind::Object, "Cube", "location", 1.0, &[0.0, 0.0, 0.0], Interpolation::Bezier).unwrap();
        d.key(Kind::Object, "Cube", "location", 20.5, &[0.1, 0.2, 0.3], Interpolation::Linear).unwrap();
        d.add_curve("Path", Curve { splines: vec![Spline { points: vec![CurvePoint { co: Vec3::X, ..Default::default() }; 3], ..Default::default() }], ..Default::default() });
        d.add_text("Hi", TextData { body: "Ünïcode \"quotes\"".into(), ..Default::default() });
        d.add_armature("Rig", Armature { bones: [("Hip".to_string(), Bone { parent: None, ..Default::default() })].into_iter().collect(), ..Default::default() });
        let s = d.scene_mut();
        s.markers.push(Marker { name: "cut".into(), frame: 12.0, camera: Some("Camera".into()) });
        s.strips.push(Strip { name: "line".into(), channel: 2, frame_start: 1.0, frame_end: 30.0, mute: false, fade_in: 0.0, fade_out: 0.0, key: Some(ScreenKey::default()), grade: Some(std::sync::Arc::new(Grade { saturation: 0.2, ..Default::default() })), kind: StripKind::Text(TextStrip { text: "Hello".into(), ..Default::default() }) });
        let s = round_trip(&d);
        assert!(s.contains("\"keys\": [[1, 0], [20.5, 0.1, \"LINEAR\"]]"), "{s}");
        assert!(s.contains("\"principled\": {\"Base Color\": [0.1, 0.2, 0.3, 1], \"Metallic\": 1, \"Roughness\": 0.25}"), "{s}");
        assert!(s.contains("[\"Noise Texture\", \"Fac\", \"Principled BSDF\", \"Roughness\"]"), "{s}");
    }
    #[test]
    fn hand_written_files_work() {
        let l = from_str(r##"{
            "genga": 1,
            "objects": {
                "Ball": {"type": "MESH", "data": "Ball", "location": [0, 0, 1], "modifiers": [{"type": "SUBSURF", "levels": 2}]},
                "Tri": {"type": "MESH", "data": "Tri", "loction": [0, 0, 0]}
            },
            "meshes": {
                "Ball": {"primitive": {"shape": "uv_sphere"}, "smooth": true, "materials": ["Red"]},
                "Tri": {"vertices": [[0,0,0],[1,0,0],[0,1,0]], "faces": [[0,1,2]], "materials": ["Blue"]}
            },
            "materials": {"Red": {"principled": {"Base Color": "#cc2222", "Roughness": 0.3}}, "Glow": {"emission": {"Strength": 5}}}
        }"##).unwrap();
        assert_eq!(l.warnings.len(), 2, "{:?}", l.warnings);
        assert!(l.warnings[0].contains("did you mean \"location\"") && l.warnings[1].contains("Blue"));
        assert_eq!(l.doc.object("Ball").unwrap().modifiers[0].name, "Subdivision");
        assert_eq!(l.doc.mesh("Ball").unwrap().vert_count(), 482);
        assert_eq!(l.doc.mesh("Tri").unwrap().face_count(), 1);
        assert!(l.doc.material("Red").unwrap().preview_color()[0] > 0.5);
    }
    #[test]
    fn errors_say_where() {
        let e = |s: &str| from_str(s).map(|_| ()).unwrap_err().to_string();
        assert!(e("{}").contains("\"genga\": 1"));
        assert!(e(r#"{"genga": 9}"#).contains("version 9"));
        assert!(e(r#"{"genga": 1, "materials": {"M": {"principled": {"Base Colour": [1,0,0]}}}}"#).contains("materials.M") );
        assert!(e(r#"{"genga": 1, "objets": {}}"#).contains("objects"));
        assert!(e(r#"{"genga": 1, "objects": {"A": {"type": "MESH", "data": "A", "location": 3}}}"#).contains("objects.A"));
    }
    #[test]
    fn saving_is_atomic_and_reloads() {
        let p = std::env::temp_dir().join(format!("genga-test-{}/a.genga", std::process::id()));
        save(&Doc::startup(), &p).unwrap();
        assert_eq!(load(&p).unwrap().doc.objects.len(), 3);
        assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
        std::fs::remove_dir_all(p.parent().unwrap()).unwrap();
    }
}
