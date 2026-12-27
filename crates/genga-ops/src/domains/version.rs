//! Versions of the whole document inside its file, and variants to choose from by looking.

use crate::{
    domains::{places, recipe},
    pictures::{Shot, sheet, shot, store},
    versions::{Inputs, ago, breed, now, choose, differences, vary},
    *,
};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Arc;

fn find<'a>(d: &'a Doc, name: &str) -> Result<&'a Arc<Version>> {
    d.history.versions.get(name).ok_or_else(|| Error::not_found("version", name, d.history.versions.keys().map(|k| &**k)))
}
/// The document as it is, without other versions inside, but with its steps.
fn as_version(s: &mut Session, note: &str) -> Version {
    let h = &s.doc.history;
    let steps = History { base: h.base.clone(), steps: h.steps.clone(), folded: h.folded, ..Default::default() };
    let doc = s.doc.clone();
    let thumbnail = if doc.objects.is_empty() { vec![] } else { pictures::png(&shot(s, &doc, &Shot { width: 240, height: 150, samples: 12, ..Default::default() })) };
    Version { doc: Doc { history: Arc::new(steps), ..doc }, note: note.into(), thumbnail: thumbnail.into(), time: now() }
}

/// Keep the document as it is now under a name, inside the same file. Versions share what is the same, so they cost little.
#[derive(Deserialize, JsonSchema)]
struct Save {
    /// default: "Version 1", "Version 2"...
    name: Option<String>,
    /// what is special about it
    note: Option<String>,
    /// replace the version of this name
    #[serde(default)]
    overwrite: bool,
}
fn save(s: &mut Session, p: Save) -> Result<Value> {
    let all = &s.doc.history.versions;
    let name = match p.name {
        Some(n) if n.trim().is_empty() => return Err(Error::invalid("the name is empty")),
        Some(n) if all.contains_key(&n) && !p.overwrite => return Err(Error::invalid(format!("there is a version \"{n}\" already; pass \"overwrite\": true to replace it"))),
        Some(n) => n,
        None => (1..).map(|i| format!("Version {i}")).find(|n| !all.contains_key(n)).unwrap(),
    };
    let v = as_version(s, p.note.as_deref().unwrap_or(""));
    Arc::make_mut(&mut s.doc.history).versions.insert(name.clone(), Arc::new(v));
    Ok(json!({ "name": name, "versions": s.doc.history.versions.len() }))
}

/// The versions in this document.
#[derive(Deserialize, JsonSchema)]
struct List {
    /// also make one picture with all of them
    #[serde(default)]
    picture: bool,
    /// where to write it
    path: Option<String>,
}
fn list(s: &mut Session, p: List) -> Result<Value> {
    let h = s.doc.history.clone();
    let mut v = json!({ "versions": h.versions.iter().map(|(n, v)| {
        let mut o = json!({ "name": n, "objects": v.doc.objects.len(), "steps": v.doc.history.folded + v.doc.history.steps.len() });
        if !v.note.is_empty() {
            o["note"] = json!(v.note);
        }
        if v.time > 0 {
            o["saved"] = json!(ago(v.time));
        }
        if journal::same_data(&v.doc, &s.doc) {
            o["same_as_now"] = json!(true);
        }
        o
    }).collect::<Vec<_>>() });
    if (p.picture || p.path.is_some()) && !h.versions.is_empty() {
        let pics: Vec<_> = h.versions.iter().filter_map(|(n, v)| Some((n.clone(), image::load_from_memory(&v.thumbnail[..]).ok()?.to_rgba8()))).collect();
        let n = pics.len();
        v["picture"] = json!(store(&sheet(&pics, (n as f32).sqrt().ceil() as usize), p.path.as_deref(), "versions")?);
    }
    Ok(v)
}

/// Go back to a version. Work that is in no version yet is kept as one first, so nothing is lost.
#[derive(Deserialize, JsonSchema)]
struct Open {
    name: String,
}
fn open(s: &mut Session, p: Open) -> Result<Value> {
    let v = find(&s.doc, &p.name)?.clone();
    let mut kept = None;
    if !s.doc.objects.is_empty() && !s.doc.history.versions.values().any(|x| journal::same_data(&x.doc, &s.doc)) {
        let name = unique_name(&format!("Before {}", p.name), |n| s.doc.history.versions.contains_key(n));
        let w = as_version(s, "kept when another version was opened");
        Arc::make_mut(&mut s.doc.history).versions.insert(name.clone(), Arc::new(w));
        kept = Some(name);
    }
    let (old, own) = (s.doc.history.clone(), v.doc.history.clone());
    s.doc = Doc { path: s.doc.path.clone(), ..v.doc.bare() };
    s.doc.history = Arc::new(History { versions: old.versions.clone(), recipes: old.recipes.clone(), base: own.base.clone(), steps: own.steps.clone(), folded: own.folded, ..Default::default() });
    let mut r = json!({ "opened": p.name, "objects": s.doc.objects.len() });
    if let Some(k) = kept {
        r["kept"] = json!(k);
    }
    Ok(r)
}

/// What is different between two versions, in words and numbers, and side by side in a picture.
#[derive(Deserialize, JsonSchema)]
struct Compare {
    /// version
    a: String,
    /// version; default: the document as it is now
    b: Option<String>,
    /// false = words only
    picture: Option<bool>,
    path: Option<String>,
}
fn compare(s: &mut Session, p: Compare) -> Result<Value> {
    let a = find(&s.doc, &p.a)?.doc.bare();
    let b = match &p.b {
        Some(n) => find(&s.doc, n)?.doc.bare(),
        None => s.doc.bare(),
    };
    let label = p.b.clone().unwrap_or("now".into());
    compare_docs(s, &a, &b, [&p.a, &label], p.picture.unwrap_or(true), p.path.as_deref())
}
pub(crate) fn compare_docs(s: &mut Session, a: &Doc, b: &Doc, names: [&str; 2], picture: bool, path: Option<&str>) -> Result<Value> {
    let (mut sa, mut sb) = (Session::with(a.clone()), Session::with(b.clone()));
    let words = differences(&mut sa, &mut sb)?;
    let size = |x: &mut Session| {
        let e = x.eval();
        let faces: usize = e.objects.values().filter_map(|o| o.mesh.as_ref()).map(|m| m.face_count()).sum();
        json!({ "objects": x.doc.objects.len(), "faces": faces, "materials": x.doc.materials.len() })
    };
    let mut r = json!({ "changes": words });
    if words.is_empty() {
        r["changes"] = json!("nothing");
    }
    r[names[0]] = size(&mut sa);
    r[names[1]] = size(&mut sb);
    if picture {
        let o = Shot { width: 560, height: 420, ..Default::default() };
        let pics = [(names[0].to_string(), shot(s, a, &o)), (names[1].to_string(), shot(s, b, &o))];
        r["picture"] = json!(store(&sheet(&pics, 2), path, "compare")?);
    }
    Ok(r)
}

/// Bring single objects over from a version, with everything parented to them. An object of the same name here is replaced.
#[derive(Deserialize, JsonSchema)]
struct Take {
    /// version
    from: String,
    /// names or patterns in that version
    objects: Names,
    /// bring them as additional copies instead of replacing
    #[serde(default)]
    copy: bool,
}
fn take(s: &mut Session, p: Take) -> Result<Value> {
    let v = find(&s.doc, &p.from)?.doc.bare();
    let mut there = Session::with(v.clone());
    let picked = there.targets(Some(&p.objects)).map_err(|e| Error::invalid(format!("in version \"{}\": {e}", p.from)))?;
    let mut names: IndexSet<String> = IndexSet::new();
    picked.iter().for_each(|n| names.extend(v.with_descendants(n)));
    let mut part = v.clone();
    part.scene = Default::default();
    part.collections.clear();
    part.worlds.clear();
    for n in v.objects.keys().filter(|n| !names.contains(*n)) {
        part.objects.shift_remove(n);
    }
    // parents and targets that stay behind
    let mut far = vec![];
    for n in &names {
        let o = &v.objects[n];
        if let Some(q) = o.parent.as_ref().filter(|q| !names.contains(*q)) {
            if s.doc.objects.contains_key(q) {
                far.push((n.clone(), q.clone()));
            } else {
                let m = there.matrix_world(n)?;
                let o = part.object_mut(n)?;
                (o.parent, o.parent_bone) = (None, Default::default());
                o.matrix_parent_inverse = Default::default();
                o.set_matrix_basis(&Mat4::from(m));
            }
        }
    }
    part.visit_refs(&mut |k, r| {
        if k == Kind::Object && r.as_ref().is_some_and(|r| !names.contains(r)) {
            *r = None;
        }
    });
    part.purge();
    let mut groups: Vec<(String, Vec<String>)> = vec![];
    if !p.copy {
        let here: IndexSet<(Kind, String)> = s.doc.orphans().into_iter().collect();
        for n in names.iter().filter(|n| s.doc.objects.contains_key(*n)).cloned().collect::<Vec<_>>() {
            groups.push((n.clone(), s.doc.collections_of(&n).map(String::from).collect()));
            s.doc.objects.shift_remove(&n);
        }
        for (k, n) in s.doc.orphans() {
            if !here.contains(&(k, n.clone())) && k != Kind::Collection {
                s.doc.detach(k, &n);
            }
        }
    }
    recipe::share_looks(&s.doc, &mut part);
    let map = s.doc.append(&part);
    for (n, q) in far {
        s.doc.object_mut(&map[&n])?.parent = Some(q);
    }
    for (n, g) in groups {
        for c in g {
            let c = s.doc.collection_mut(&c)?;
            if !c.objects.contains(&map[&n]) {
                c.objects.push(map[&n].clone());
            }
        }
    }
    let tops: Vec<String> = picked.iter().map(|n| map[n].clone()).collect();
    super::file::select(s, &tops);
    Ok(places(s, &tops))
}

/// Rename a version or change its note.
#[derive(Deserialize, JsonSchema)]
struct Rename {
    name: String,
    to: Option<String>,
    note: Option<String>,
}
fn rename(s: &mut Session, p: Rename) -> Result<Value> {
    let mut v = (**find(&s.doc, &p.name)?).clone();
    let to = p.to.unwrap_or(p.name.clone());
    if to != p.name && s.doc.history.versions.contains_key(&to) {
        return Err(Error::invalid(format!("there is a version \"{to}\" already")));
    }
    if let Some(n) = p.note {
        v.note = n;
    }
    let all = &mut Arc::make_mut(&mut s.doc.history).versions;
    let i = all.get_index_of(&p.name).unwrap();
    all.shift_remove(&p.name);
    all.shift_insert(i, to.clone(), Arc::new(v));
    Ok(json!({ "name": to }))
}

/// Delete versions.
#[derive(Deserialize, JsonSchema)]
struct Remove {
    versions: Names,
}
fn remove(s: &mut Session, p: Remove) -> Result<Value> {
    let all: Vec<String> = s.doc.history.versions.keys().cloned().collect();
    let mut out = vec![];
    for n in p.versions.list() {
        let hit: Vec<&String> = all.iter().filter(|a| matches(n, a)).collect();
        if hit.is_empty() {
            find(&s.doc, n)?;
        }
        out.extend(hit.into_iter().cloned());
    }
    let h = Arc::make_mut(&mut s.doc.history);
    out.iter().for_each(|n| _ = h.versions.shift_remove(n));
    Ok(json!({ "removed": out }))
}

// ================================================================ variants

/// Make many variants at once and one numbered picture of them; take the best with version.pick, or mix two with version.breed.
///
/// Of a recipe: `{"recipe": "Chair", "count": 12}`; of an asset in the scene: `{"object": "Chair"}`; of anything else with steps that have open values: `{"operators": [{"op": "object.transform", "params": {"objects": "Sun", "rotation": [{"$range": [10, 80]}, 0, 0]}}, {"op": "material.set", "params": {"material": "Wall", "color": {"$pick": ["red", "teal", "sand"]}}}]}`.
#[derive(Deserialize, JsonSchema)]
struct Vary {
    /// recipe name, see recipe.list
    recipe: Option<String>,
    /// asset made with recipe.run; default: the selected one
    object: Option<String>,
    /// steps to run on a copy of this document, with $range and $pick where values are open
    operators: Option<Vec<Value>>,
    /// how many (default 9, at most 36)
    count: Option<usize>,
    /// another number = other variants
    seed: Option<u64>,
    /// 0..1, how far from the present values: default 1 for a recipe, 0.5 for an asset
    spread: Option<f32>,
    /// recipe inputs that stay the same in all variants
    #[serde(default)]
    inputs: Inputs,
    /// where to write the picture
    path: Option<String>,
}
fn vary_op(s: &mut Session, p: Vary) -> Result<Value> {
    let count = p.count.unwrap_or(9);
    if !(1..=36).contains(&count) {
        return Err(Error::invalid("count can be 1 to 36"));
    }
    let seed = p.seed.unwrap_or(1);
    if let Some(ops) = p.operators {
        let ops = Value::Array(ops);
        let mut rng = Rng::new(seed.wrapping_mul(77) + 5);
        // every open value goes evenly through its range
        let slots = { let mut n = 0; choose(&ops, &mut || { n += 1; 0.0 })?; n };
        if slots == 0 {
            return Err(Error::invalid("the operators have no open values: write {\"$range\": [low, high]} or {\"$pick\": [...]} where the variants should differ"));
        }
        let order: Vec<Vec<usize>> = (0..slots).map(|_| { let mut v: Vec<usize> = (0..count).collect(); for n in (1..count).rev() { v.swap(n, rng.index(n + 1)); } v }).collect();
        let mut list = vec![];
        for i in 0..count {
            let mut k = 0;
            let (steps, values) = choose(&ops, &mut || { k += 1; (order[k - 1][i] as f32 + rng.f32()) / count as f32 })?;
            list.push(json!({ "values": values, "steps": steps }));
        }
        let state = json!({ "kind": "operators", "list": list });
        return show(s, state, p.path.as_deref());
    }
    let (r, key, root, base) = match (&p.recipe, &p.object) {
        (Some(_), Some(_)) => return Err(Error::invalid("give \"recipe\" or \"object\", not both")),
        (Some(n), None) => {
            let r = recipe::find_recipe(&s.doc, n)?;
            let i = inputs_of(&r, &Inputs::new())?;
            ((*r).clone(), n.clone(), None, i)
        }
        (None, o) => {
            let root = recipe::root_of(&s.doc, &s.target(o.as_deref())?).map_err(|e| Error::invalid(format!("{e}. Give \"recipe\" or \"operators\"")))?;
            let (r, key, i) = recipe::link_of(&s.doc, &root)?;
            let i = inputs_of(&r, &i)?;
            (r, key, Some(root), i)
        }
    };
    let fixed = p.inputs;
    let mut base = base;
    base.extend(inputs_of(&r, &fixed)?.into_iter().filter(|(k, _)| fixed.contains_key(k)));
    let spread = p.spread.unwrap_or(if root.is_some() { 0.5 } else { 1.0 }).clamp(0.0, 1.0);
    let mut list = vary(&r, &base, &fixed, count, spread, seed)?;
    // the first is what there is already, to compare with
    list[0] = base;
    show(s, json!({ "kind": "recipe", "recipe": key, "object": root, "list": list }), p.path.as_deref())
}
use recipe::inputs_of;

/// Pictures of all variants in one, and remember them for picking.
fn show(s: &mut Session, state: Value, path: Option<&str>) -> Result<Value> {
    let list = state["list"].as_array().cloned().unwrap_or_default();
    let mut pics = vec![];
    let mut told = vec![];
    let columns = (list.len() as f32).sqrt().ceil() as usize;
    if state["kind"] == "recipe" {
        let r = recipe::find_recipe(&s.doc, state["recipe"].as_str().unwrap_or(""))?;
        let first = list[0].as_object().cloned().unwrap_or_default();
        for (i, v) in list.iter().enumerate() {
            s.progress(i as f32 / list.len() as f32, &format!("variant {}", i + 1))?;
            let inputs = v.as_object().cloned().unwrap_or_default();
            let mut o = json!({ "number": i + 1 });
            match recipe::build(&r, &inputs, "Variant") {
                Ok(d) => {
                    let names: Vec<String> = d.objects.iter().filter(|(_, o)| o.data.is_geometry()).map(|x| x.0.clone()).collect();
                    pics.push(((i + 1).to_string(), shot(s, &d, &Shot { width: 300, height: 300, samples: 16, focus: names, ..Default::default() })));
                }
                Err(e) => {
                    o["problem"] = json!(e.to_string());
                    pics.push((format!("{} does not work", i + 1), image::RgbaImage::from_pixel(300, 300, image::Rgba([60, 40, 40, 255]))));
                }
            }
            let own: Inputs = inputs.into_iter().filter(|(k, x)| i == 0 || first.get(k) != Some(x)).collect();
            o["inputs"] = Value::Object(own);
            told.push(o);
        }
    } else {
        let doc = s.doc.bare();
        for (i, v) in list.iter().enumerate() {
            s.progress(i as f32 / list.len() as f32, &format!("variant {}", i + 1))?;
            let mut t = Session::with(doc.clone());
            t.recording = false;
            let mut o = json!({ "number": i + 1, "values": v["values"] });
            if let Err(e) = t.call("recipe.do", json!({ "steps": v["steps"] })) {
                o["problem"] = json!(e.to_string());
            }
            pics.push(((i + 1).to_string(), shot(s, &t.doc, &Shot { width: 320, height: 240, samples: 16, ..Default::default() })));
            told.push(o);
        }
    }
    let picture = store(&sheet(&pics, columns), path, "variants")?;
    Arc::make_mut(&mut s.doc.history).variants = Some(Arc::new(state));
    Ok(json!({ "picture": picture, "variants": told }))
}
fn last(s: &Session) -> Result<Arc<Value>> {
    s.doc.history.variants.clone().ok_or_else(|| Error::invalid("there are no variants yet; make some with version.vary"))
}
fn nth(v: &Value, n: usize) -> Result<&Value> {
    let all = v["list"].as_array().map_or(0, |a| a.len());
    n.checked_sub(1).and_then(|i| v["list"].get(i)).ok_or_else(|| Error::invalid(format!("there is no variant {n}; there are 1 to {all}")))
}

/// Take one of the variants from the last version.vary or version.breed: the asset gets its inputs, a recipe is placed with them, steps are done for real.
#[derive(Deserialize, JsonSchema)]
struct Pick {
    /// number in the picture
    number: usize,
    /// where to put it, when it is a new asset
    location: Option<Xyz>,
    /// name for a new asset
    name: Option<String>,
}
fn pick(s: &mut Session, p: Pick) -> Result<Value> {
    let v = last(s)?;
    let x = nth(&v, p.number)?;
    // remembered as what it does, so that the step still works when the variants are gone
    let (op, params) = if v["kind"] == "operators" {
        ("recipe.do", json!({ "steps": x["steps"] }))
    } else if let Some(o) = v["object"].as_str().filter(|o| s.doc.objects.contains_key(*o)) {
        ("recipe.set", json!({ "objects": o, "inputs": x }))
    } else {
        let mut q = json!({ "name": v["recipe"], "inputs": x });
        for (k, a) in [("location", json!(p.location)), ("as", json!(p.name))] {
            if !a.is_null() {
                q[k] = a;
            }
        }
        ("recipe.run", q)
    };
    let r = s.sub(op, params.clone())?;
    s.as_step = Some((op.into(), params));
    Ok(r)
}

/// Mix two variants into new ones, with a little chance of their own: again and again until it is right.
#[derive(Deserialize, JsonSchema)]
struct Breed {
    /// two numbers from the last picture
    parents: [usize; 2],
    /// how many (default 9)
    count: Option<usize>,
    seed: Option<u64>,
    /// 0..1, how much is new (default 0.2)
    spread: Option<f32>,
    path: Option<String>,
}
fn breed_op(s: &mut Session, p: Breed) -> Result<Value> {
    let v = last(s)?;
    if v["kind"] != "recipe" {
        return Err(Error::invalid("only variants of recipes can be mixed; for operators use version.vary with narrower ranges"));
    }
    let count = p.count.unwrap_or(9);
    if !(1..=36).contains(&count) {
        return Err(Error::invalid("count can be 1 to 36"));
    }
    let r = recipe::find_recipe(&s.doc, v["recipe"].as_str().unwrap_or(""))?;
    let [a, b] = [nth(&v, p.parents[0])?, nth(&v, p.parents[1])?].map(|x| x.as_object().cloned().unwrap_or_default());
    let mut list = vec![a.clone(), b.clone()];
    list.extend(breed(&r, &a, &b, count.saturating_sub(2).max(1), p.spread.unwrap_or(0.2).clamp(0.0, 1.0), p.seed.unwrap_or(1))?);
    list.truncate(count.max(3));
    show(s, json!({ "kind": "recipe", "recipe": v["recipe"], "object": v["object"], "list": list }), p.path.as_deref())
}

pub(crate) fn register(r: &mut Registry) {
    r.op("version.save", save);
    r.op("version.list", list).read_only();
    r.op("version.open", open);
    r.op("version.compare", compare).read_only();
    r.op("version.take", take);
    r.op("version.rename", rename);
    r.op("version.remove", remove);
    r.op("version.vary", vary_op);
    r.op("version.pick", pick);
    r.op("version.breed", breed_op);
}
