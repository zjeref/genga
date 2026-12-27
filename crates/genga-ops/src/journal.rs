//! Every successful operator call is kept in the document (`Doc::history`), so that any step can be
//! changed later and the rest done again.

use crate::{patch, *};
use genga_core::*;
use std::sync::Arc;

/// More steps than this, or this much text in their parameters: the oldest melt into the starting
/// point and can no longer be edited.
pub const MAX_STEPS: usize = 1000;
pub const MAX_BYTES: usize = 8 << 20;

/// These look after the history themselves.
const NO_STEP: [&str; 14] = [
    "recipe.change", "recipe.remove", "recipe.insert", "recipe.move", "recipe.disable", "recipe.fold", "recipe.save", "recipe.delete", "version.save", "version.open", "version.remove", "version.rename", "version.vary", "version.breed",
];
/// What these bring in does not depend on the scene, and getting it again can be slow or impossible.
fn once(op: &str) -> bool {
    op.starts_with("gen.") || op == "file.import" || op == "file.append"
}

/// What happened when steps ran again.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Replayed {
    /// steps that ran
    pub ran: usize,
    /// {"step", "op", "why"} of those that could not
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl Session {
    /// Note a finished call in the history.
    pub(crate) fn record(&mut self, op: &str, params: &Value, before: &Doc) {
        let said = self.as_step.take();
        if self.was_replaced() {
            // a new document: history starts here, or is the one that came with the file
            if self.doc.history.base.is_none() {
                let doc = Arc::new(self.doc.bare());
                Arc::make_mut(&mut self.doc.history).base = Some(doc);
            }
        } else if !NO_STEP.contains(&op) && !same(before, &self.doc) {
            let (op, params) = said.unwrap_or((op.into(), params.clone()));
            let mut step = Step { who: self.who.clone(), group: self.group.clone(), made: made(before, &self.doc), picks: picks(before, &op, &params), op, params, ..Default::default() };
            if once(&step.op) {
                step.kept = Some(Arc::new(effect(before, &self.doc)));
            }
            self.add_step(before, step);
        }
        self.tip = Arc::new(self.doc.bare());
    }
    /// Changes made directly on `doc` (dragging, scripts) since the last step become a step too.
    pub(crate) fn catch_up(&mut self, label: &str) {
        if same_data(&self.tip, &self.doc) {
            return;
        }
        let before = self.tip.clone();
        match by_hand(&before, &self.doc) {
            Ok(steps) => {
                for (op, params) in steps {
                    let step = Step { who: self.who.clone(), group: label.into(), made: made(&before, &self.doc), picks: picks(&before, &op, &params), op, params, ..Default::default() };
                    self.add_step(&before, step);
                }
            }
            Err(e) => log::warn!("a change could not be kept in the history: {e}"),
        }
        self.tip = Arc::new(self.doc.bare());
    }
    fn add_step(&mut self, before: &Doc, step: Step) {
        let now = Arc::new(self.doc.bare());
        let h = Arc::make_mut(&mut self.doc.history);
        if h.base.is_none() {
            h.base = Some(Arc::new(before.bare()));
            h.snaps.clear();
        }
        if let Some(p) = h.steps.last().and_then(|l| merged(l, &step)) {
            // the same thing again, as when dragging: one step, not a hundred
            let l = Arc::make_mut(h.steps.last_mut().unwrap());
            l.params = p;
            l.made.extend(step.made);
            let n = h.steps.len();
            h.snaps.retain(|s| s.0 < n);
            h.snaps.push((n, now));
            return;
        }
        h.steps.push(Arc::new(step));
        let n = h.steps.len();
        h.snaps.push((n, now));
        thin(&mut h.snaps, n);
        if n > MAX_STEPS || n % 64 == 0 && h.steps.iter().map(|s| size_of(&s.params)).sum::<usize>() > MAX_BYTES {
            fold(h, n / 5);
        }
    }

    /// Put `steps` in place of the history and work them out again. Steps before `first` are the
    /// same as they were. `gone` = names that are no longer made, and why.
    pub(crate) fn replay(&mut self, first: usize, steps: Vec<Arc<Step>>, mut gone: IndexMap<String, String>) -> Result<Replayed> {
        let old = self.doc.history.clone();
        let base = old.base.clone().ok_or_else(|| Error::invalid("nothing has been done yet: the history is empty"))?;
        let (from, start) = old.snaps.iter().rev().find(|s| s.0 <= first).cloned().unwrap_or((0, base.clone()));
        let path = self.doc.path.clone();
        self.doc = Doc { path, ..(*start).clone() };
        let mut snaps: Vec<(usize, Arc<Doc>)> = old.snaps.iter().filter(|s| s.0 <= from).cloned().collect();
        let mut out = Replayed::default();
        let mut renamed: IndexMap<String, String> = IndexMap::new();
        let mut done: Vec<Arc<Step>> = steps[..from].to_vec();
        let count = steps.len();
        for (i, s) in steps.into_iter().enumerate().skip(from) {
            if count - from > 20 {
                self.progress((i - from) as f32 / (count - from) as f32, &format!("step {} of {count}: {}", i + 1, s.op))?;
            }
            let number = old.folded + i + 1;
            if s.off {
                for (_, n) in &s.made {
                    gone.insert(n.clone(), format!("step {number} is switched off"));
                }
                done.push(s);
                continue;
            }
            let before = self.doc.clone();
            let mut step = (*s).clone();
            if !renamed.is_empty() {
                swap_names(&mut step.params, &renamed);
            }
            match self.run_again(&mut step, number, &gone, &mut out.notes) {
                Ok(()) => {
                    step.problem = None;
                    let now = made(&before, &self.doc);
                    // what it makes may have other names now; later steps must follow
                    for ((k, was), (_, is)) in s.made.iter().zip(now.iter()).filter(|(a, b)| a.0 == b.0) {
                        gone.shift_remove(was);
                        if was != is && (k == "object" || !renamed.contains_key(was)) {
                            renamed.insert(was.clone(), is.clone());
                        }
                    }
                    for (_, n) in s.made.iter().filter(|(k, n)| !now.iter().any(|(l, m)| k == l && n == m) && !renamed.contains_key(n)) {
                        gone.insert(n.clone(), format!("step {number} no longer makes it"));
                    }
                    step.made = now;
                    step.picks = picks(&before, &step.op, &step.params);
                    out.ran += 1;
                }
                Err(e) => {
                    self.doc = before;
                    let why = e.to_string();
                    for (_, n) in &s.made {
                        gone.insert(n.clone(), format!("step {number} did not work"));
                    }
                    out.skipped.push(json!({ "step": number, "op": step.op, "why": why }));
                    step.problem = Some(why);
                }
            }
            done.push(if step == *s { s } else { Arc::new(step) });
            if (i + 1) % 8 == 0 || count - i <= 8 {
                snaps.push((i + 1, Arc::new(self.doc.bare())));
            }
        }
        thin(&mut snaps, count);
        self.tip = Arc::new(self.doc.bare());
        self.doc.history = Arc::new(History { base: Some(base), steps: done, snaps, ..(*old).clone() });
        Ok(out)
    }
    fn run_again(&mut self, step: &mut Step, number: usize, gone: &IndexMap<String, String>, notes: &mut Vec<String>) -> Result<()> {
        if let Some(k) = &step.kept {
            return self.put_back(&k.clone());
        }
        if let Some(n) = find_picks(self, step) {
            notes.push(format!("step {number} ({}): {n}", step.op));
        }
        for _ in 0..24 {
            match self.call(&step.op, step.params.clone()) {
                Ok(_) => return Ok(()),
                Err(Error::NotFound { kind, name, hint }) => {
                    // one of several is missing: go on with the others
                    let mut dropped = false;
                    drop_name(&mut step.params, &name, &mut dropped);
                    if dropped {
                        notes.push(format!("step {number} ({}): went on without \"{name}\"{}", step.op, gone.get(&name).map(|w| format!(" ({w})")).unwrap_or_default()));
                        continue;
                    }
                    if let Some(w) = gone.get(&name) {
                        return Err(Error::other(format!("it needs {kind} \"{name}\", and {w}")));
                    }
                    let all: Vec<String> = Kind::parse(&kind).map(|k| self.doc.names(k).into_iter().map(String::from).collect()).unwrap_or_default();
                    match error::closest(&name, all.iter().map(|s| &**s)) {
                        Some(c) if c != name => {
                            notes.push(format!("step {number} ({}): \"{name}\" is gone, used \"{c}\" instead", step.op));
                            swap_names(&mut step.params, &[(name.clone(), c.to_string())].into_iter().collect());
                        }
                        _ => return Err(Error::NotFound { kind, name, hint }),
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Err(Error::other("too many missing names"))
    }
    /// Datablocks that a step brought in, without doing it again.
    fn put_back(&mut self, k: &Kept) -> Result<()> {
        let map = self.doc.append(&k.doc);
        let new = |n: &String| map.get(n).cloned().unwrap_or(n.clone());
        self.doc.selection = Selection { active: k.doc.selection.active.as_ref().map(new), objects: k.doc.selection.objects.iter().map(new).collect(), ..Default::default() };
        Ok(())
    }
}

/// Changes made without an operator, as operator calls.
fn by_hand(a: &Doc, b: &Doc) -> Result<Vec<(String, Value)>> {
    let mut out = vec![];
    let p = patch::diff(a, b)?;
    let selected = a.selection != b.selection;
    // a single value reads best as prop.set
    let single = match (p.len(), p.iter().next()) {
        (1, Some((k, Value::Object(blocks)))) if k == "scene" => leaf(blocks).map(|(path, v)| json!({ "kind": "scene", "path": path, "value": v })),
        (1, Some((k, Value::Object(blocks)))) if blocks.len() == 1 => {
            let (name, c) = blocks.iter().next().unwrap();
            c.as_object().filter(|c| !c.contains_key("+")).and_then(leaf).map(|(path, v)| json!({ "kind": Kind::parse(k).map_or("", |k| k.label()), "name": name, "path": path, "value": v }))
        }
        _ => None,
    };
    match single {
        Some(s) if !selected => out.push(("prop.set".into(), s)),
        _ if !p.is_empty() || selected => {
            let mut v = json!({});
            if !p.is_empty() {
                v["data"] = Value::Object(p);
            }
            if selected {
                v["select"] = patch::selection(&b.selection);
            }
            out.push(("data.patch".into(), v));
        }
        _ => {}
    }
    // picking in edit mode
    for (name, m) in &b.meshes {
        let Some(old) = a.meshes.get(name).filter(|o| !Arc::ptr_eq(o, m)) else { continue };
        if (&old.vert_select, &old.edge_select, &old.face_select) == (&m.vert_select, &m.edge_select, &m.face_select) {
            continue;
        }
        let Some(object) = b.objects.iter().find(|(_, o)| o.data == ObjectData::Mesh(name.clone())).map(|o| o.0) else { continue };
        let list = |s: &Buf<u8>| s.iter().enumerate().filter(|x| *x.1 != 0).map(|x| x.0).collect::<Vec<_>>();
        let select = if !list(&m.face_select).is_empty() {
            json!({ "faces": list(&m.face_select) })
        } else if !list(&m.edge_select).is_empty() {
            json!({ "edges": list(&m.edge_select) })
        } else if !list(&m.vert_select).is_empty() {
            json!({ "verts": list(&m.vert_select) })
        } else {
            json!("none")
        };
        out.push(("mesh.select".into(), json!({ "object": object, "select": by_meaning(b, object, m, &select).unwrap_or(select) })));
    }
    Ok(out)
}
/// The only changed value and its path, when there is just one that prop.set can write.
fn leaf(c: &serde_json::Map<String, Value>) -> Option<(String, Value)> {
    let (k, v) = (c.len() == 1).then(|| c.iter().next().unwrap())?;
    if k == "-" || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') || v.is_object() || v.as_array().is_some_and(|a| a.len() > 16 || a.iter().any(|x| x.is_object())) {
        return None;
    }
    Some((k.clone(), v.clone()))
}
/// A selection that says what was meant ("the top") instead of numbers, if one fits exactly.
fn by_meaning(doc: &Doc, object: &str, want: &Mesh, select: &Value) -> Option<Value> {
    if select.is_string() || registry().get("mesh.select").is_err() || want.face_count() > 200_000 {
        return None;
    }
    let domain = select.as_object()?.keys().next()?.clone();
    let mut tries = vec![json!("all"), json!("boundary")];
    let sides = ["top", "bottom", "front", "back", "left", "right"];
    tries.extend(sides.iter().map(|s| json!({ "side": s })));
    if domain == "faces" {
        tries.extend(sides.iter().map(|s| json!({ "facing": s })));
        tries.extend(want.materials.iter().flatten().map(|m| json!({ "material": m })));
        tries.extend([json!({ "largest": 1 }), json!({ "largest": 2 })]);
        tries.extend(sides.iter().map(|s| json!({ "not": { "side": s } })));
    }
    let mut t = Session::with(Doc { history: Default::default(), ..doc.clone() });
    t.recording = false;
    for c in tries {
        if t.call("mesh.select", json!({ "object": object, "select": c, "domain": domain.trim_end_matches('s') })).is_ok() {
            let m = t.doc.mesh_of(object).ok()?;
            if (&m.vert_select, &m.edge_select, &m.face_select) == (&want.vert_select, &want.edge_select, &want.face_select) {
                return Some(c);
            }
        }
    }
    None
}

/// Same data, whatever the history says? Compares pointers.
pub(crate) fn same_data(a: &Doc, b: &Doc) -> bool {
    fn eq<T>(a: &IndexMap<String, Arc<T>>, b: &IndexMap<String, Arc<T>>) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|((k, v), (l, w))| Arc::ptr_eq(v, w) && k == l)
    }
    Arc::ptr_eq(&a.scene, &b.scene)
        && eq(&a.objects, &b.objects)
        && eq(&a.meshes, &b.meshes)
        && eq(&a.curves, &b.curves)
        && eq(&a.texts, &b.texts)
        && eq(&a.lights, &b.lights)
        && eq(&a.cameras, &b.cameras)
        && eq(&a.armatures, &b.armatures)
        && eq(&a.materials, &b.materials)
        && eq(&a.node_groups, &b.node_groups)
        && eq(&a.worlds, &b.worlds)
        && eq(&a.images, &b.images)
        && eq(&a.sounds, &b.sounds)
        && eq(&a.actions, &b.actions)
        && eq(&a.collections, &b.collections)
        && a.selection == b.selection
}
pub(crate) fn same(a: &Doc, b: &Doc) -> bool {
    Arc::ptr_eq(&a.history, &b.history) && same_data(a, b)
}
/// Names in `b` that are not in `a`.
fn made(a: &Doc, b: &Doc) -> Vec<(String, String)> {
    Kind::ALL.iter().flat_map(|k| b.names(*k).into_iter().filter(|n| !a.contains(*k, n)).map(|n| (k.label().to_string(), n.to_string()))).collect()
}
/// New datablocks of a step.
fn effect(a: &Doc, b: &Doc) -> Kept {
    let mut k = Kept::default();
    for kind in Kind::ALL {
        for n in b.names(*kind) {
            if !a.contains(*kind, n) {
                k.doc.copy_block(b, *kind, n);
            }
        }
    }
    k.doc.selection = b.selection.clone();
    k
}
/// Keep every document of the last 8 steps, every 8th of the last 128, and every 64th before that.
fn thin(snaps: &mut Vec<(usize, Arc<Doc>)>, n: usize) {
    snaps.retain(|(i, _)| n - (*i).min(n) < 8 || i % 64 == 0 || i % 8 == 0 && n - i < 128);
}
/// Melt at least `n` of the oldest steps into the starting point.
pub(crate) fn fold(h: &mut History, n: usize) -> usize {
    let Some((k, doc)) = h.snaps.iter().find(|s| s.0 >= n).cloned() else { return 0 };
    h.base = Some(doc);
    h.steps.drain(..k);
    h.folded += k;
    h.snaps.retain(|s| s.0 > k);
    h.snaps.iter_mut().for_each(|s| s.0 -= k);
    k
}
fn size_of(v: &Value) -> usize {
    match v {
        Value::String(s) => s.len() + 2,
        Value::Array(a) => a.iter().map(size_of).sum::<usize>() + 2,
        Value::Object(o) => o.iter().map(|(k, v)| k.len() + 4 + size_of(v)).sum(),
        _ => 6,
    }
}

/// Parameters of one step that does what `a` and then `b` did, if they are the same thing twice.
fn merged(a: &Step, b: &Step) -> Option<Value> {
    if a.op != b.op || a.who != b.who || a.off || a.group != b.group || !b.made.is_empty() && a.op != "data.patch" {
        return None;
    }
    let (x, y) = (a.params.as_object()?, b.params.as_object()?);
    match &*a.op {
        "object.select" => (y.get("action").is_none_or(|v| v == "set" || v == "replace")).then(|| b.params.clone()),
        "mesh.select" => (x.get("object") == y.get("object") && y.get("mode").is_none_or(|m| m == "set" || m == "replace")).then(|| b.params.clone()),
        "data.patch" => {
            // only a new selection, or exactly the same values changed again
            let keys = |v: &serde_json::Map<String, Value>| v.get("data").map(paths).unwrap_or_default();
            let (p, q) = (keys(x), keys(y));
            if x.contains_key("select") && !y.contains_key("select") || p.iter().any(|k| !q.contains(k)) {
                return None;
            }
            Some(b.params.clone())
        }
        "object.transform" => {
            let same = |k: &str| x.get(k) == y.get(k);
            if !["objects", "space", "pivot"].into_iter().all(same) {
                return None;
            }
            let rest = |m: &serde_json::Map<String, Value>| m.keys().filter(|k| !["objects", "space", "pivot"].contains(&&***k)).cloned().collect::<Vec<_>>();
            let (p, q) = (rest(x), rest(y));
            if p == ["move"] && q == ["move"] {
                let v = |m: &serde_json::Map<String, Value>| m["move"].as_array().map(|a| a.iter().map(|n| n.as_f64().unwrap_or(0.0)).collect::<Vec<_>>()).filter(|a| a.len() == 3);
                let (v, w) = (v(x)?, v(y)?);
                let mut out = b.params.clone();
                out["move"] = json!([0, 1, 2].map(|i| ((v[i] + w[i]) * 1e6).round() / 1e6));
                return Some(out);
            }
            let absolute = |k: &String| ["location", "rotation", "scale"].contains(&&**k);
            let whole = |k: &String| y[k].as_array().is_none_or(|a| a.iter().all(|v| !v.is_null()));
            (p.iter().chain(&q).all(absolute) && p.iter().all(|k| q.contains(k) && whole(k))).then(|| b.params.clone())
        }
        "prop.set" | "scene.set" | "material.set" | "clay.set" | "modifier.set" | "recipe.set" | "world.set" | "constraint.set" | "text.set" | "node.set" => {
            // absolute values of the same thing: the last ones count, if they cover the earlier ones
            let (p, q) = (paths(&a.params), paths(&b.params));
            let id = |m: &serde_json::Map<String, Value>| ["object", "objects", "material", "name", "kind", "path", "modifier", "node", "owner", "constraint", "bone"].map(|k| m.get(k).cloned());
            let names = |v: &Value| v.get("shapes").map(|s| s.as_array().map_or(vec![s["name"].clone()], |a| a.iter().map(|s| s["name"].clone()).collect()));
            (id(x) == id(y) && names(&a.params) == names(&b.params) && p.iter().all(|k| q.contains(k))).then(|| b.params.clone())
        }
        _ => None,
    }
}
/// Paths of all values in nested objects and lists of objects.
fn paths(v: &Value) -> Vec<String> {
    fn walk(v: &Value, at: &str, out: &mut Vec<String>) {
        match v {
            Value::Object(o) => o.iter().for_each(|(k, v)| walk(v, &format!("{at}/{k}"), out)),
            Value::Array(a) if a.iter().any(|x| x.is_object()) => a.iter().enumerate().for_each(|(i, v)| walk(v, &format!("{at}/{i}"), out)),
            _ => out.push(at.into()),
        }
    }
    let mut out = vec![];
    walk(v, "", &mut out);
    out
}

fn swap_names(v: &mut Value, map: &IndexMap<String, String>) {
    match v {
        Value::String(s) => {
            if let Some(n) = map.get(s) {
                *s = n.clone();
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| swap_names(x, map)),
        Value::Object(o) => o.iter_mut().for_each(|(k, x)| if !["type", "shape", "text", "op", "preset", "description"].contains(&&**k) { swap_names(x, map) }),
        _ => {}
    }
}
/// Take a name out of lists that have others.
fn drop_name(v: &mut Value, name: &str, hit: &mut bool) {
    match v {
        Value::Array(a) if a.len() > 1 && a.iter().any(|x| x == name) && a.iter().all(|x| x.is_string()) => {
            a.retain(|x| x != name);
            *hit = true;
        }
        Value::Array(a) => a.iter_mut().for_each(|x| drop_name(x, name, hit)),
        Value::Object(o) => o.values_mut().for_each(|x| drop_name(x, name, hit)),
        _ => {}
    }
}

// ---------------------------------------------------------------- elements picked by number

const FACES: [&str; 2] = ["faces", "linked"];
const EDGES: [&str; 4] = ["edges", "loop", "ring", "edge"];
const VERTS: [&str; 1] = ["verts"];

/// Every list of element numbers in the parameters of a mesh operator: (domain 0..3, numbers).
fn numbers<'a>(v: &'a mut Value, out: &mut Vec<(usize, Vec<&'a mut Value>)>) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(|x| numbers(x, out)),
        Value::Object(o) => {
            for (k, x) in o {
                let domain = if VERTS.contains(&&**k) { 0 } else if EDGES.contains(&&**k) { 1 } else if FACES.contains(&&**k) { 2 } else { 3 };
                match x {
                    Value::Number(_) if domain < 3 => out.push((domain, vec![x])),
                    x if domain < 3 && x.as_array().is_some_and(|a| !a.is_empty() && a.iter().all(|n| n.is_u64())) => out.push((domain, x.as_array_mut().unwrap().iter_mut().collect())),
                    x => numbers(x, out),
                }
            }
        }
        _ => {}
    }
}
fn mesh_for<'a>(doc: &'a Doc, params: &Value) -> Option<&'a Arc<Mesh>> {
    let name = params.get("object").or(params.get("objects")).and_then(|o| o.as_str()).map(String::from).or(doc.selection.active.clone())?;
    doc.mesh_of(&name).ok()
}
/// Middle (0..1 inside the mesh's box) and direction of an element.
fn spot(m: &Mesh, b: &Aabb, normals: &[Vec3], domain: usize, i: usize) -> Option<[f32; 6]> {
    let (p, n) = match domain {
        0 => (*m.positions.get(i)?, Vec3::ZERO),
        1 => {
            let [x, y] = m.edges.get(i)?.map(|v| m.positions[v as usize]);
            let d = (y - x).normalize_or_zero();
            // the same edge either way round
            ((x + y) * 0.5, if d.x + d.y * 1.01 + d.z * 1.02 < 0.0 { -d } else { d })
        }
        _ => {
            if i >= m.face_count() {
                return None;
            }
            (m.face_center(i), *normals.get(i)?)
        }
    };
    let q = (p - b.min) / b.size().max(Vec3::splat(1e-9));
    Some([q.x, q.y, q.z, n.x, n.y, n.z].map(|v| (v * 1e4).round() / 1e4))
}
/// Where the elements that a step picks by number are.
fn picks(before: &Doc, op: &str, params: &Value) -> Value {
    if !op.starts_with("mesh.") {
        return Value::Null;
    }
    let mut p = params.clone();
    let mut lists = vec![];
    numbers(&mut p, &mut lists);
    let Some(m) = mesh_for(before, params).filter(|_| !lists.is_empty()) else { return Value::Null };
    if lists.iter().map(|l| l.1.len()).sum::<usize>() > 2000 {
        // too many to follow one by one
        return json!({ "count": [m.vert_count(), m.edge_count(), m.face_count()] });
    }
    let (b, normals) = (m.bounds(), m.face_normals());
    let at: Vec<Vec<Option<[f32; 6]>>> = lists.iter().map(|(d, l)| l.iter().map(|n| spot(m, &b, &normals, *d, n.as_u64().unwrap_or(u64::MAX) as usize)).collect()).collect();
    json!({ "count": [m.vert_count(), m.edge_count(), m.face_count()], "at": at })
}
/// If the mesh has other elements than when the numbers were picked, find the nearest ones now.
fn find_picks(s: &Session, step: &mut Step) -> Option<String> {
    if step.picks.is_null() {
        return None;
    }
    let count: Vec<usize> = serde_json::from_value(step.picks["count"].clone()).ok()?;
    let m = mesh_for(&s.doc, &step.params)?;
    if count == [m.vert_count(), m.edge_count(), m.face_count()] {
        return None;
    }
    let at: Vec<Vec<Option<[f32; 6]>>> = serde_json::from_value(step.picks["at"].clone()).unwrap_or_default();
    let mut lists = vec![];
    numbers(&mut step.params, &mut lists);
    if at.len() != lists.len() {
        return Some("it picks elements by number, and the mesh has changed: check the result".into());
    }
    let (b, normals) = (m.bounds(), m.face_normals());
    for ((domain, list), at) in lists.into_iter().zip(at) {
        let n = [m.vert_count(), m.edge_count(), m.face_count()][domain];
        let all: Vec<[f32; 6]> = (0..n).map(|i| spot(m, &b, &normals, domain, i).unwrap_or([9.0; 6])).collect();
        for (x, a) in list.into_iter().zip(at) {
            let Some(a) = a else { continue };
            // direction counts as much as a fifth of the size
            let far = |q: &[f32; 6]| (0..3).map(|i| (q[i] - a[i]).powi(2)).sum::<f32>() + 0.04 * (3..6).map(|i| (q[i] - a[i]).powi(2)).sum::<f32>();
            if let Some(i) = (0..n).min_by(|i, j| far(&all[*i]).total_cmp(&far(&all[*j]))) {
                *x = json!(i);
            }
        }
    }
    Some("it picks elements by number, and the mesh has changed: took the ones nearest to where they were".into())
}
