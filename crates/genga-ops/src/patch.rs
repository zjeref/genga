//! The difference between two documents as JSON, and putting it into another one.
//!
//! ```json
//! {"objects": {"Cube": {"location": [0, 0, 2]}, "Ball": null, "New": {"+": {"type": "EMPTY"}}}}
//! ```
//! Only what changed is there. `null` = removed, `"+"` = a whole new datablock as files write it,
//! `"-"` inside a map = keys that are gone.

use genga_core::*;

pub fn diff(a: &Doc, b: &Doc) -> Result<serde_json::Map<String, Value>> {
    let mut out = serde_json::Map::new();
    for kind in Kind::ALL.iter().copied().chain([Kind::Scene]) {
        let mut blocks = serde_json::Map::new();
        for n in b.names(kind) {
            if a.shares(b, kind, n) {
                continue;
            }
            let new = || Ok::<_, Error>(json!({ "+": file::block(b, kind, n)? }));
            let v = if !a.contains(kind, n) {
                Some(new()?)
            } else if kind == Kind::Mesh {
                (!same_mesh(a.mesh(n)?, b.mesh(n)?)).then(new).transpose()?
            } else {
                changed(&a.to_value(kind, n)?, &b.to_value(kind, n)?)
            };
            if let Some(v) = v {
                blocks.insert(if kind == Kind::Scene { "scene".into() } else { n.into() }, v);
            }
        }
        if kind != Kind::Scene {
            for n in a.names(kind) {
                if !b.contains(kind, n) {
                    blocks.insert(n.into(), Value::Null);
                }
            }
        }
        if !blocks.is_empty() {
            let v = if kind == Kind::Scene { blocks.shift_remove("scene").unwrap() } else { Value::Object(blocks) };
            out.insert(kind.plural().into(), v);
        }
    }
    Ok(out)
}
/// Equal except for what is selected in edit mode?
pub(crate) fn same_mesh(a: &Mesh, b: &Mesh) -> bool {
    let plain = |m: &Mesh| Mesh { vert_select: Buf::new(), edge_select: Buf::new(), face_select: Buf::new(), ..m.clone() };
    plain(a) == plain(b)
}
pub(crate) fn changed(a: &Value, b: &Value) -> Option<Value> {
    if a == b {
        return None;
    }
    let (Value::Object(x), Value::Object(y)) = (a, b) else { return Some(b.clone()) };
    let mut out = serde_json::Map::new();
    for (k, v) in y {
        match x.get(k) {
            None => _ = out.insert(k.clone(), v.clone()),
            Some(old) => {
                if let Some(c) = changed(old, v) {
                    out.insert(k.clone(), c);
                }
            }
        }
    }
    let gone: Vec<&String> = x.keys().filter(|k| !y.contains_key(*k)).collect();
    if !gone.is_empty() {
        out.insert("-".into(), json!(gone));
    }
    Some(Value::Object(out))
}
pub(crate) fn merge(v: &mut Value, p: &Value) {
    match (v, p) {
        (Value::Object(o), Value::Object(p)) => {
            for (k, x) in p {
                if k == "-" {
                    for g in x.as_array().into_iter().flatten().filter_map(|g| g.as_str()) {
                        o.shift_remove(g);
                    }
                } else if let Some(old) = o.get_mut(k) {
                    merge(old, x);
                } else {
                    o.insert(k.clone(), x.clone());
                }
            }
        }
        (v, p) => *v = p.clone(),
    }
}

pub fn apply(doc: &mut Doc, patch: &serde_json::Map<String, Value>) -> Result<()> {
    // new blocks together, so that they can refer to each other
    let mut new = json!({ "genga": file::VERSION });
    for (section, blocks) in patch {
        let kind = Kind::parse(section)?;
        if kind == Kind::Scene {
            let mut v = doc.to_value(kind, "")?;
            merge(&mut v, blocks);
            doc.set_value(kind, "", v).map_err(|e| Error::invalid(format!("scene: {e}")))?;
            continue;
        }
        for (name, p) in blocks.as_object().ok_or_else(|| Error::invalid(format!("\"{section}\" is an object: name -> changes")))? {
            if p.is_null() {
                if doc.contains(kind, name) {
                    doc.detach(kind, name);
                    if kind == Kind::Object {
                        doc.selection.objects.shift_remove(name);
                        doc.selection.active.take_if(|a| a == name);
                    }
                }
            } else if let Some(b) = p.get("+") {
                new[kind.plural()][name] = b.clone();
            } else {
                let mut v = doc.to_value(kind, name)?;
                merge(&mut v, p);
                doc.set_value(kind, name, v).map_err(|e| Error::invalid(format!("{} \"{name}\": {e}", kind.label())))?;
            }
        }
    }
    let l = file::from_value(new.clone())?;
    for kind in Kind::ALL {
        for name in l.doc.names(*kind) {
            doc.copy_block(&l.doc, *kind, name);
        }
    }
    Ok(())
}
/// Selection as JSON, and back.
pub(crate) fn selection(s: &Selection) -> Value {
    json!({ "active": s.active, "objects": s.objects, "mode": s.mode })
}
pub(crate) fn select(doc: &mut Doc, v: &Value) -> Result<()> {
    let objects: IndexSet<String> = v["objects"].as_array().into_iter().flatten().filter_map(|o| o.as_str()).filter(|o| doc.objects.contains_key(*o)).map(String::from).collect();
    let active = v["active"].as_str().filter(|a| doc.objects.contains_key(*a)).map(String::from);
    let mode = if v["mode"].is_null() { Mode::Object } else { serde_json::from_value(v["mode"].clone())? };
    doc.selection = Selection { active, objects, mode, ..doc.selection.clone() };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_difference_applied_gives_the_other_document() {
        let a = Doc::startup();
        let mut b = a.clone();
        b.object_mut("Cube").unwrap().location.x = 1.5;
        b.object_mut("Cube").unwrap().props.insert("tag".into(), json!("x"));
        b.scene_mut().frame_end = 48;
        b.remove(Kind::Object, "Light").unwrap();
        let mut m = Primitive::Cube { size: 1.0 }.build();
        m.touch();
        m.materials = vec![Some("Red".into())];
        b.add_material("Red", Material::simple([1.0, 0.0, 0.0], 0.0, 0.3));
        b.add_mesh("Box", m);
        b.add_object("Box", Object::new(ObjectData::Mesh("Box".into())));
        b.material_mut("Material").unwrap().node_tree.nodes["Principled BSDF"].inputs.insert("Roughness".into(), SocketValue::Float(0.1));
        let p = diff(&a, &b).unwrap();
        assert_eq!(p["objects"]["Cube"], json!({ "location": [1.5, 0.0, 0.0], "props": { "tag": "x" } }));
        assert_eq!(p["objects"]["Light"], Value::Null);
        assert_eq!(p["scene"], json!({ "frame_end": 48 }));
        assert!(p.contains_key("materials") && p["materials"]["Material"].get("+").is_none());
        let mut c = a.clone();
        apply(&mut c, &p).unwrap();
        assert!(diff(&b, &c).unwrap().is_empty(), "{:?}", diff(&b, &c));
        assert_eq!(c.objects["Cube"], b.objects["Cube"]);
        assert!(diff(&a, &a.clone()).unwrap().is_empty());
        // and back
        apply(&mut c, &diff(&b, &a).unwrap()).unwrap();
        assert_eq!(c.objects["Cube"], a.objects["Cube"]);
        let e = apply(&mut c, json!({ "objects": { "Cub": { "location": [0, 0, 0] } } }).as_object().unwrap()).unwrap_err().to_string();
        assert!(e.contains("Cube"), "{e}");
    }
}
