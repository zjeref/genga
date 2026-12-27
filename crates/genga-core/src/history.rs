//! What happened to a document: every step with its parameters, kept versions, and the parametric
//! assets (recipes) used in it. Travels with the document, also through undo.

use crate::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub struct History {
    /// the document before the first step; `None` = nothing recorded yet
    pub base: Option<Arc<Doc>>,
    pub steps: Vec<Arc<Step>>,
    /// older steps that were melted into `base`
    pub folded: usize,
    /// documents after n steps, so that going back is quick. Not saved.
    pub snaps: Vec<(usize, Arc<Doc>)>,
    pub versions: IndexMap<String, Arc<Version>>,
    /// recipes that objects in this document were made with, by name
    pub recipes: IndexMap<String, Arc<Value>>,
    /// the last set of variants shown (`version.vary`)
    pub variants: Option<Arc<Value>>,
}

/// One successful operator call.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    pub op: String,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub params: Value,
    /// "window", "agent", "script"...
    #[serde(skip_serializing_if = "String::is_empty")]
    pub who: String,
    /// several steps that belong together (a batch, a request) have the same text here
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// left out when replaying
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    /// why it could not run the last time
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// datablocks it made: [kind, name]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<(String, String)>,
    /// where the elements picked by number were, to find them again: {"count": [v, e, f], "faces": [[x, y, z, nx, ny, nz]...]}
    #[serde(skip_serializing_if = "Value::is_null")]
    pub picks: Value,
    /// what an import or a generated model brought in, so that it need not run again
    #[serde(skip)]
    pub kept: Option<Arc<Kept>>,
}
/// The effect of a step: new and changed datablocks, and the names of removed ones.
#[derive(Clone, Debug, Default)]
pub struct Kept {
    pub doc: Doc,
    pub removed: Vec<(Kind, String)>,
}
impl PartialEq for Kept {
    fn eq(&self, o: &Self) -> bool {
        std::ptr::eq(self, o)
    }
}

/// The whole document at some moment, under a name, with the steps that led there (in
/// `doc.history`). Shares its data with the current one.
#[derive(Clone, Debug, Default)]
pub struct Version {
    pub doc: Doc,
    pub note: String,
    /// small PNG
    pub thumbnail: Buf<u8>,
    /// when it was saved, seconds since 1970
    pub time: u64,
}

macro_rules! per_kind {
    ($f:ident) => {
        $f!(Object objects, Mesh meshes, Curve curves, Text texts, Light lights, Camera cameras, Armature armatures, Material materials, NodeGroup node_groups, World worlds, Image images, Sound sounds, Action actions, Collection collections)
    };
}
impl Doc {
    /// Is this datablock the same allocation in both documents?
    pub fn shares(&self, o: &Doc, kind: Kind, name: &str) -> bool {
        macro_rules! m {
            ($($k:ident $f:ident),*) => {
                match kind {
                    Kind::Scene => Arc::ptr_eq(&self.scene, &o.scene),
                    $(Kind::$k => matches!((self.$f.get(name), o.$f.get(name)), (Some(a), Some(b)) if Arc::ptr_eq(a, b)),)*
                }
            };
        }
        per_kind!(m)
    }
    /// Put the datablock of `from` here under the same name, sharing the data.
    pub fn copy_block(&mut self, from: &Doc, kind: Kind, name: &str) -> bool {
        self.copy_block_as(from, kind, name, name)
    }
    pub fn copy_block_as(&mut self, from: &Doc, kind: Kind, name: &str, new: &str) -> bool {
        macro_rules! m {
            ($($k:ident $f:ident),*) => {
                match kind {
                    Kind::Scene => { self.scene = from.scene.clone(); true }
                    $(Kind::$k => match from.$f.get(name) { Some(v) => { self.$f.insert(new.into(), v.clone()); true } None => false },)*
                }
            };
        }
        per_kind!(m)
    }
    /// Equal content (edit-mode selection counts)?
    pub fn same_block(&self, o: &Doc, kind: Kind, name: &str) -> bool {
        macro_rules! m {
            ($($k:ident $f:ident),*) => {
                match kind {
                    Kind::Scene => Arc::ptr_eq(&self.scene, &o.scene) || self.scene == o.scene,
                    $(Kind::$k => matches!((self.$f.get(name), o.$f.get(name)), (Some(a), Some(b)) if Arc::ptr_eq(a, b) || a == b),)*
                }
            };
        }
        per_kind!(m)
    }
    /// The same document without history, versions and recipes.
    pub fn bare(&self) -> Doc {
        Doc { history: Default::default(), ..self.clone() }
    }
}

// ---------------------------------------------------------------- files

/// Documents inside the history are written like the file itself, but a datablock that is the same
/// as in the current document is just `"="`, and the same as in an earlier version `"=Its name"`.
pub(crate) fn to_value(now: &Doc) -> Result<Option<Value>> {
    let h = &*now.history;
    let mut out = serde_json::Map::new();
    let mut pool: Vec<(String, &Doc)> = vec![];
    if let Some(b) = &h.base {
        if h.folded > 0 {
            out.insert("folded".into(), json!(h.folded));
        }
        out.insert("base".into(), write_doc(b, now, &pool)?);
        pool.push(("@base".into(), &**b));
        out.insert("steps".into(), write_steps(&h.steps, now, &pool)?);
    }
    if !h.recipes.is_empty() {
        out.insert("recipes".into(), json!(h.recipes));
    }
    let mut versions = serde_json::Map::new();
    for (name, v) in &h.versions {
        let mut o = json!({ "time": v.time });
        if !v.note.is_empty() {
            o["note"] = json!(v.note);
        }
        if !v.thumbnail.is_empty() {
            use base64::Engine;
            o["thumbnail"] = json!(base64::engine::general_purpose::STANDARD.encode(&v.thumbnail[..]));
        }
        o["doc"] = write_doc(&v.doc, now, &pool)?;
        // its own steps; most are those of the document
        let own = &*v.doc.history;
        if let Some(b) = &own.base {
            if !h.base.as_ref().is_some_and(|x| Arc::ptr_eq(x, b)) {
                o["base"] = write_doc(b, now, &pool)?;
            }
            if own.folded > 0 {
                o["folded"] = json!(own.folded);
            }
            let same = own.steps.iter().zip(&h.steps).take_while(|(a, b)| Arc::ptr_eq(a, b) || a == b).count();
            o["same_steps"] = json!(same);
            o["steps"] = write_steps(&own.steps[same..], now, &pool)?;
        }
        versions.insert(name.clone(), o);
        pool.push((name.clone(), &v.doc));
    }
    if !versions.is_empty() {
        out.insert("versions".into(), Value::Object(versions));
    }
    Ok((!out.is_empty()).then_some(Value::Object(out)))
}
fn write_steps(steps: &[Arc<Step>], now: &Doc, pool: &[(String, &Doc)]) -> Result<Value> {
    let mut out = vec![];
    for s in steps {
        let mut v = serde_json::to_value(&**s)?;
        if let Some(k) = &s.kept {
            v["kept"] = write_doc(&k.doc, now, pool)?;
            if !k.removed.is_empty() {
                v["removed"] = json!(k.removed.iter().map(|(k, n)| [k.label(), n]).collect::<Vec<_>>());
            }
        }
        out.push(v);
    }
    Ok(Value::Array(out))
}
fn read_steps(v: Option<Value>, now: &Doc, pool: &IndexMap<String, Doc>) -> Result<Vec<Arc<Step>>> {
    let Some(Value::Array(steps)) = v else { return Ok(vec![]) };
    let mut out = vec![];
    for mut s in steps {
        let m = s.as_object_mut();
        let (kept, removed) = m.map_or((None, None), |m| (m.shift_remove("kept"), m.shift_remove("removed")));
        let mut step: Step = serde_json::from_value(s)?;
        if let Some(k) = kept {
            let removed: Vec<(String, String)> = removed.map(serde_json::from_value).transpose()?.unwrap_or_default();
            let removed = removed.into_iter().map(|(k, n)| Kind::parse(&k).map(|k| (k, n))).collect::<Result<_>>()?;
            step.kept = Some(Arc::new(Kept { doc: read_doc(k, now, pool)?, removed }));
        }
        out.push(Arc::new(step));
    }
    Ok(out)
}
fn same_saved(a: &Doc, b: &Doc, kind: Kind, name: &str) -> bool {
    if a.shares(b, kind, name) {
        return true;
    }
    if kind == Kind::Mesh {
        // files have no edit-mode selection
        let plain = |d: &Doc| d.meshes.get(name).map(|m| Mesh { vert_select: Buf::new(), edge_select: Buf::new(), face_select: Buf::new(), ..(**m).clone() });
        return matches!((plain(a), plain(b)), (Some(a), Some(b)) if a == b);
    }
    a.same_block(b, kind, name)
}
fn write_doc(d: &Doc, now: &Doc, pool: &[(String, &Doc)]) -> Result<Value> {
    let entry = |kind: Kind, name: &str| -> Result<Value> {
        if same_saved(d, now, kind, name) {
            return Ok(json!("="));
        }
        if let Some((l, _)) = pool.iter().rev().find(|(_, p)| same_saved(d, p, kind, name)) {
            return Ok(json!(format!("={l}")));
        }
        file::block(d, kind, name)
    };
    let mut root = serde_json::Map::new();
    root.insert("scene".into(), entry(Kind::Scene, "")?);
    for kind in Kind::ALL {
        let mut out = serde_json::Map::new();
        for name in d.names(*kind) {
            out.insert(name.into(), entry(*kind, name)?);
        }
        if !out.is_empty() {
            root.insert(kind.plural().into(), Value::Object(out));
        }
    }
    let sel = &d.selection;
    if *sel != Selection::default() {
        root.insert("selection".into(), json!({ "active": sel.active, "objects": sel.objects, "mode": sel.mode, "active_bone": sel.active_bone, "bones": sel.bones }));
    }
    Ok(Value::Object(root))
}

pub(crate) fn from_value(v: Value, now: &Doc) -> Result<History> {
    let Value::Object(mut o) = v else { return Err(Error::invalid("\"history\" must be an object")) };
    let mut h = History { folded: o.get("folded").and_then(|f| f.as_u64()).unwrap_or(0) as usize, ..Default::default() };
    let mut pool: IndexMap<String, Doc> = IndexMap::new();
    if let Some(b) = o.shift_remove("base") {
        let d = read_doc(b, now, &pool)?;
        pool.insert("@base".into(), d.clone());
        h.base = Some(Arc::new(d));
        h.steps = read_steps(o.shift_remove("steps"), now, &pool)?;
    }
    if let Some(r) = o.shift_remove("recipes") {
        h.recipes = serde_json::from_value(r)?;
    }
    if let Some(Value::Object(vs)) = o.shift_remove("versions") {
        for (name, mut v) in vs {
            let mut d = read_doc(v["doc"].take(), now, &pool)?;
            pool.insert(name.clone(), d.clone());
            if let Some(same) = v["same_steps"].as_u64() {
                let base = if v["base"].is_object() { Some(Arc::new(read_doc(v["base"].take(), now, &pool)?)) } else { h.base.clone() };
                let mut steps = h.steps.get(..same as usize).unwrap_or(&h.steps).to_vec();
                steps.extend(read_steps(Some(v["steps"].take()), now, &pool)?);
                d.history = Arc::new(History { base, steps, folded: v["folded"].as_u64().unwrap_or(0) as usize, ..Default::default() });
            }
            use base64::Engine;
            let thumbnail = v["thumbnail"].as_str().and_then(|t| base64::engine::general_purpose::STANDARD.decode(t).ok()).unwrap_or_default().into();
            let v = Version { doc: d, note: v["note"].as_str().unwrap_or("").into(), thumbnail, time: v["time"].as_u64().unwrap_or(0) };
            h.versions.insert(name, Arc::new(v));
        }
    }
    Ok(h)
}
fn read_doc(v: Value, now: &Doc, pool: &IndexMap<String, Doc>) -> Result<Doc> {
    let Value::Object(mut v) = v else { return Err(Error::invalid("a document inside the history must be an object")) };
    let selection = v.shift_remove("selection");
    // blocks that are written out are parsed like a file
    let mut own = json!({ "genga": file::VERSION });
    if v.get("scene").is_some_and(|s| s.is_object()) {
        own["scene"] = v["scene"].clone();
    }
    for (section, blocks) in &v {
        let Some(b) = blocks.as_object().filter(|_| section != "scene") else { continue };
        own[section] = Value::Object(b.iter().filter(|(_, x)| !x.is_string()).map(|(k, x)| (k.clone(), x.clone())).collect());
    }
    let own = file::from_value(own)?.doc;
    let mut d = Doc { path: now.path.clone(), ..Doc::default() };
    let mut put = |kind: Kind, name: &str, x: &Value| {
        let from = match x.as_str() {
            None => Some(&own),
            Some("=") => Some(now),
            Some(l) => pool.get(l.trim_start_matches('=')),
        };
        if !from.is_some_and(|f| d.copy_block(f, kind, name)) {
            return Err(Error::invalid(format!("{} \"{name}\" is missing", kind.label())));
        }
        Ok(())
    };
    for (section, blocks) in &v {
        if section == "scene" {
            put(Kind::Scene, "", blocks)?;
            continue;
        }
        let kind = Kind::parse(section)?;
        for (name, x) in blocks.as_object().into_iter().flatten() {
            put(kind, name, x)?;
        }
    }
    if let Some(s) = selection {
        let text = |k: &str| s[k].as_str().map(String::from);
        let set = |k: &str| s[k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
        d.selection = Selection { active: text("active"), objects: set("objects"), mode: serde_json::from_value(s["mode"].clone()).unwrap_or_default(), active_bone: text("active_bone"), bones: set("bones") };
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_survives_a_file_and_shares_its_data() {
        let base = Doc::startup();
        let mut d = base.clone();
        d.object_mut("Cube").unwrap().location.z = 2.0;
        let old = d.clone();
        d.object_mut("Cube").unwrap().location.z = 3.0;
        let mut m = Primitive::Cube { size: 1.0 }.build();
        m.touch();
        m.positions.make_mut()[0].x += 0.1;
        d.add_mesh("Edited", m);
        let with_mesh = d.clone();
        let step = |op: &str, p: Value| Arc::new(Step { op: op.into(), params: p, who: "agent".into(), ..Default::default() });
        let mut h = History { base: Some(Arc::new(base)), steps: vec![step("object.transform", json!({ "move": [0, 0, 3] }))], ..Default::default() };
        h.versions.insert("low".into(), Arc::new(Version { doc: old, note: "first try".into(), thumbnail: vec![1u8, 2, 3].into(), time: 5 }));
        h.versions.insert("later".into(), Arc::new(Version { doc: with_mesh, ..Default::default() }));
        d.history = Arc::new(h);
        let text = file::to_string(&d).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        // only the moved cube is written again
        assert_eq!(v["history"]["base"]["meshes"]["Cube"], "=");
        assert_eq!(v["history"]["versions"]["low"]["doc"]["objects"]["Cube"]["location"], json!([0, 0, 2]));
        assert_eq!(v["history"]["versions"]["later"]["doc"]["meshes"]["Edited"], "=");
        let l = file::from_str(&text).unwrap();
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        let r = &l.doc.history;
        assert_eq!(r.versions["low"].doc.object("Cube").unwrap().location.z, 2.0);
        assert_eq!(r.versions["low"].thumbnail[..], [1, 2, 3]);
        assert!(r.versions["later"].doc.shares(&l.doc, Kind::Mesh, "Edited"));
        assert_eq!(r.base.as_ref().unwrap().selection, Doc::startup().selection);
        assert_eq!(r.steps, d.history.steps);
        assert_eq!(file::to_string(&l.doc).unwrap(), text);
    }
}
