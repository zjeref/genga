//! Writing .blend files, for Blender 4.2 and newer.
//!
//! A file carries a description of its own structures, and Blender converts what it reads to the ones
//! it has today. So only the fields that matter are written (`layout.txt`), and the file says that it
//! comes from Blender 4.2: newer ones then bring it up to date the way they do with their own old files.
//! Found out from files made with Blender, not from Blender's source code.

mod anim;
pub mod data;
mod mesh;
mod nodes;
pub mod out;
mod ready;
mod rig;
mod scene;

use super::fields;
use crate::ExportOptions;
use genga_core::*;
use out::{Out, Rec, To, cut};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

struct Write {
    doc: Doc,
    o: Out,
    /// where every datablock will be, and its name in the file
    ids: HashMap<(Kind, String), (To, String)>,
    /// things that Blender lacks, and who has them
    missing: BTreeMap<String, Vec<String>>,
    /// parts of actions: action, what it moves, whose nodes
    actions: HashMap<(String, anim::Side, String), Option<To>>,
    /// names of actions in the file
    labels: HashSet<String>,
    animations: bool,
}

pub fn export(path: &Path, doc: &Doc, o: &ExportOptions) -> Result<Vec<String>> {
    let mut missing = BTreeMap::new();
    let doc = ready::ready(doc, o, &mut missing)?;
    let mut w = Write { doc, o: Out::default(), ids: HashMap::new(), missing, actions: HashMap::new(), labels: HashSet::new(), animations: o.animations };
    let bytes = w.everything(path)?;
    crate::write_file(path, &bytes)?;
    Ok(super::listed(w.missing).collect())
}

impl Write {
    fn lacks(&mut self, what: impl Into<String>, who: &str) {
        self.missing.entry(what.into()).or_default().push(who.into());
    }
    fn to(&self, kind: Kind, name: &str) -> To {
        self.ids.get(&(kind, name.to_string())).map_or(To(0), |i| i.0)
    }
    fn to_some(&self, kind: Kind, name: &Option<String>) -> To {
        name.as_deref().map_or(To(0), |n| self.to(kind, n))
    }
    /// The record of a datablock with its address and name in place.
    fn start(&mut self, kind: Kind, name: &str, structure: &str, code: &str) -> Rec {
        let mut r = self.o.rec(structure);
        let (address, short) = self.ids[&(kind, name.to_string())].clone();
        r.address = address;
        r.set("id.name", &format!("{code}{short}"));
        r
    }
    fn names(&self, kind: Kind) -> Vec<String> {
        self.doc.names(kind).into_iter().map(String::from).collect()
    }

    fn everything(&mut self, path: &Path) -> Result<Vec<u8>> {
        for kind in Kind::ALL.iter().copied() {
            let mut taken = HashSet::new();
            for n in self.names(kind) {
                // names have 63 bytes at most
                let mut short = cut(&n, 63).to_string();
                let mut k = 0;
                while !taken.insert(short.clone()) {
                    k += 1;
                    short = format!("{}.{k:03}", cut(&n, 58));
                }
                let address = self.o.rec("Link").address;
                self.ids.insert((kind, n), (address, short));
            }
            if kind == Kind::Action {
                self.labels = taken;
            }
        }
        let scene = self.scene();
        for n in self.names(Kind::Collection) {
            self.collection(&n);
        }
        for n in self.names(Kind::Object) {
            self.object(&n);
        }
        for n in self.names(Kind::Mesh) {
            self.mesh(&n);
        }
        for n in self.names(Kind::Curve) {
            self.curve(&n);
        }
        for n in self.names(Kind::Text) {
            self.text(&n);
        }
        for n in self.names(Kind::Light) {
            self.light(&n);
        }
        for n in self.names(Kind::Camera) {
            self.camera(&n);
        }
        for n in self.names(Kind::Armature) {
            self.armature(&n);
        }
        for n in self.names(Kind::Material) {
            self.material(&n);
        }
        for n in self.names(Kind::NodeGroup) {
            self.node_group(&n);
        }
        for n in self.names(Kind::World) {
            self.world(&n);
        }
        for n in self.names(Kind::Image) {
            self.image(&n);
        }
        self.unused_actions();
        let mut g = self.o.rec("FileGlobal");
        let (scene, layer) = scene;
        g.set("subvstr", "  62").set("curscene", scene).set("cur_view_layer", layer).set("filename", &path.to_string_lossy().into_owned());
        let o = std::mem::take(&mut self.o);
        if o.too_big {
            return Err(Error::unsupported("one part of the scene needs more than 2 GB, which a .blend file cannot hold; make that mesh simpler (modifier.add with DECIMATE) or split it"));
        }
        Ok(o.finish(&g))
    }

    /// Custom properties.
    fn props(&mut self, r: &mut Rec, props: &serde_json::Map<String, Value>) {
        if props.is_empty() {
            return;
        }
        let mut g = self.o.rec("IDProperty");
        g.set("type", 6);
        self.group(&mut g, props);
        let to = self.o.put(&g);
        r.set("id.properties", to);
    }
    fn group(&mut self, g: &mut Rec, props: &serde_json::Map<String, Value>) {
        let all: Vec<Rec> = props.iter().filter_map(|(k, v)| {
            let mut p = self.o.rec("IDProperty");
            p.set("name", k.as_str());
            self.property(&mut p, v).then_some(p)
        }).collect();
        g.set("len", all.len());
        self.o.list(g, "data.group", all);
    }
    /// The value goes into a property that has its name already. Sizes and kinds as Blender numbers them.
    fn property(&mut self, p: &mut Rec, v: &Value) -> bool {
        let double = |p: &mut Rec, x: f64| {
            let b = x.to_bits();
            p.set("type", 8).set("data.val", b as u32 as i32).set("data.val2", (b >> 32) as u32 as i32);
        };
        match v {
            Value::Bool(b) => _ = p.set("type", 10).set("data.val", *b),
            Value::Number(n) => match n.as_i64().and_then(|i| i32::try_from(i).ok()) {
                Some(i) => _ = p.set("type", 1).set("data.val", i),
                None => double(p, n.as_f64().unwrap_or(0.0)),
            },
            Value::String(s) => {
                let to = self.o.text(s);
                p.set("type", 0).set("len", s.len() + 1).set("totallen", s.len() + 1).set("data.pointer", to);
            }
            Value::Array(a) if !a.is_empty() && a.iter().all(|v| v.is_number()) => {
                let whole: Option<Vec<i32>> = a.iter().map(|v| v.as_i64().and_then(|i| i32::try_from(i).ok())).collect();
                let bytes: Vec<u8> = match &whole {
                    Some(v) => v.iter().flat_map(|v| v.to_le_bytes()).collect(),
                    None => a.iter().flat_map(|v| v.as_f64().unwrap_or(0.0).to_le_bytes()).collect(),
                };
                let to = self.o.raw(&bytes);
                p.set("type", 5).set("subtype", if whole.is_some() { 1 } else { 8 }).set("len", a.len()).set("totallen", a.len()).set("data.pointer", to);
            }
            Value::Object(m) => {
                p.set("type", 6);
                self.group(p, m);
            }
            _ => return false,
        }
        true
    }

    /// `Material **mat` of an object or its data.
    fn slots(&mut self, all: &[Option<String>]) -> To {
        let to: Vec<To> = all.iter().map(|m| self.to_some(Kind::Material, m)).collect();
        self.o.pointers(&to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ImportOptions, blend::import};

    /// Written and read again.
    fn again(d: &Doc, name: &str) -> (Doc, Vec<String>) {
        let path = std::env::temp_dir().join(format!("genga-write-{}-{name}.blend", std::process::id()));
        export(&path, d, &ExportOptions { animations: true, ..Default::default() }).unwrap();
        let r = import(&path, &ImportOptions::default()).unwrap();
        let _ = std::fs::remove_file(path);
        (r.doc, r.warnings)
    }

    #[test]
    fn a_scene_comes_back_the_same() {
        let d = import(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/blend/sample.blend")), &ImportOptions::default()).unwrap().doc;
        let (b, warnings) = again(&d, "sample");
        assert!(warnings.is_empty(), "{warnings:?}");
        let all = |d: &Doc| -> BTreeMap<String, Value> {
            [Kind::Scene].iter().chain(Kind::ALL).flat_map(|k| d.names(*k).into_iter().map(|n| (format!("{} {n}", k.label()), d.to_value(*k, n).unwrap())).collect::<Vec<_>>()).collect()
        };
        let (a, b) = (all(&d), all(&b));
        let mut wrong = vec![];
        for (k, v) in &a {
            match b.get(k) {
                Some(w) => differ(k, v, w, &mut wrong),
                None => wrong.push(format!("{k} is gone")),
            }
        }
        wrong.extend(b.keys().filter(|k| !a.contains_key(*k)).map(|k| format!("{k} is new")));
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
    fn differ(at: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))).for_each(|k| differ(&format!("{at}.{k}"), x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), out)),
            (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x.iter().zip(y).enumerate().for_each(|(i, (x, y))| differ(&format!("{at}[{i}]"), x, y, out)),
            _ => {
                let near = a.as_f64().zip(b.as_f64()).is_some_and(|(x, y)| (x - y).abs() <= 1e-5 * x.abs().max(1.0));
                if !near && a != b {
                    out.push(format!("{at}: {:.80} -> {:.80}", a.to_string(), b.to_string()));
                }
            }
        }
    }
}
