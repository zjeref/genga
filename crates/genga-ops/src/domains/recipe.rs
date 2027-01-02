//! The steps a document was made with, and recipes: parametric assets made of steps.

use crate::{
    domains::{object::*, places},
    expr::{self, Vars},
    journal::Replayed,
    *,
};
use genga_core::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{cell::Cell, path::PathBuf, sync::Arc};

// ================================================================ steps

/// Steps by their numbers.
#[derive(Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Numbers {
    One(usize),
    Many(Vec<usize>),
}
impl Numbers {
    fn list(&self) -> &[usize] {
        match self {
            Numbers::One(n) => std::slice::from_ref(n),
            Numbers::Many(v) => v,
        }
    }
}
/// Position of step number `n` in the list.
fn at(h: &History, n: usize) -> Result<usize> {
    if h.steps.is_empty() {
        return Err(Error::invalid("the history is empty: nothing has been done yet"));
    }
    if n <= h.folded && n > 0 {
        return Err(Error::invalid(format!("step {n} is too old: steps 1 to {} are part of the starting point now. The oldest that can be changed is {}", h.folded, h.folded + 1)));
    }
    if n == 0 || n > h.folded + h.steps.len() {
        return Err(Error::invalid(format!("there is no step {n}; there are steps {} to {}. See recipe.steps", h.folded + 1, h.folded + h.steps.len())));
    }
    Ok(n - h.folded - 1)
}
fn answer(s: &Session, r: Replayed, step: Option<usize>) -> Value {
    let mut v = json!({ "steps": s.doc.history.folded + s.doc.history.steps.len(), "ran": r.ran });
    if let Some(n) = step {
        v["step"] = json!(n);
    }
    if !r.skipped.is_empty() {
        v["skipped"] = json!(r.skipped);
    }
    if !r.notes.is_empty() {
        v["notes"] = json!(r.notes);
    }
    v
}

/// What was done to this document, step by step, with the parameters. Any step can be changed later: see recipe.change.
#[derive(Deserialize, JsonSchema)]
struct Steps {
    /// only the last n (default 30; 0 = all)
    last: Option<usize>,
    /// only steps whose operator, parameters or names mention this
    search: Option<String>,
}
fn steps(s: &mut Session, p: Steps) -> Result<Value> {
    let h = &s.doc.history;
    let n = match p.last {
        Some(0) => usize::MAX,
        n => n.unwrap_or(30),
    };
    let find = p.search.map(|f| f.to_lowercase());
    let hits: Vec<Value> = h
        .steps
        .iter()
        .enumerate()
        .filter(|(_, x)| find.as_ref().is_none_or(|f| x.op.contains(f.as_str()) || file::compact(&x.params).to_lowercase().contains(f.as_str()) || x.made.iter().any(|m| m.1.to_lowercase().contains(f.as_str()))))
        .map(|(i, x)| {
            let mut v = json!({ "step": h.folded + i + 1, "op": x.op, "params": brief(&x.params) });
            if !x.who.is_empty() {
                v["who"] = json!(x.who);
            }
            if !x.group.is_empty() {
                v["part_of"] = json!(x.group);
            }
            let made: Vec<&String> = x.made.iter().filter(|m| m.0 == "object" || m.0 == "material").map(|m| &m.1).take(8).collect();
            if !made.is_empty() {
                v["made"] = json!(made);
            }
            if x.off {
                v["off"] = json!(true);
            }
            if let Some(e) = &x.problem {
                v["problem"] = json!(e);
            }
            if !x.picks.is_null() {
                v["by_number"] = json!(true);
            }
            v
        })
        .collect();
    let skip = hits.len().saturating_sub(n);
    let mut out = json!({ "steps": &hits[skip..] });
    if skip > 0 {
        out["earlier"] = json!(skip);
    }
    if h.folded > 0 {
        out["folded"] = json!(format!("steps 1 to {} are part of the starting point and cannot be changed", h.folded));
    }
    Ok(out)
}
/// Long texts and lists shortened, for reading.
pub(crate) fn brief(v: &Value) -> Value {
    match v {
        Value::String(s) if s.len() > 160 => json!(format!("{}... ({} characters)", s.chars().take(60).collect::<String>(), s.len())),
        Value::Array(a) if a.len() > 24 && !a[0].is_object() => {
            let mut b: Vec<Value> = a[..12].iter().map(brief).collect();
            b.push(json!(format!("... {} more", a.len() - 12)));
            Value::Array(b)
        }
        Value::Array(a) => Value::Array(a.iter().map(brief).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), brief(v))).collect()),
        v => v.clone(),
    }
}

/// Change a step done earlier and do everything after it again: make the table top wider in step 3 and all that was built on it follows.
///
/// `params` are merged into the old ones (`null` takes one out); keys may be paths: `{"shapes[2].size": [1, 1, 2]}`. Steps that no longer work are skipped and listed with the reason. Undo brings everything back.
#[derive(Deserialize, JsonSchema)]
struct Change {
    /// number from recipe.steps
    step: usize,
    params: serde_json::Map<String, Value>,
    /// use exactly these parameters instead of merging
    #[serde(default)]
    replace: bool,
}
fn change(s: &mut Session, p: Change) -> Result<Value> {
    let h = s.doc.history.clone();
    let i = at(&h, p.step)?;
    let mut step = (*h.steps[i]).clone();
    let known: Vec<String> = registry().get(&step.op)?.params().iter().map(|p| p.0.to_string()).collect();
    if p.replace {
        step.params = Value::Object(p.params);
    } else {
        if !step.params.is_object() {
            step.params = json!({});
        }
        for (k, v) in p.params {
            let head = k.split(['.', '[']).next().unwrap_or("");
            if !known.is_empty() && !known.iter().any(|x| x == head) {
                return Err(Error::invalid(format!("{}: {}", step.op, Error::not_found("parameter", head, known.iter().map(|s| &**s)))));
            }
            set_path(&mut step.params, &k, v)?;
        }
    }
    // names it made may be mentioned later; `made` stays to follow them
    step.problem = None;
    step.kept = None;
    let mut steps = h.steps.clone();
    steps[i] = Arc::new(step);
    let r = s.replay(i, steps, IndexMap::new())?;
    if let Some(x) = r.skipped.iter().find(|x| x["step"] == p.step) {
        return Err(Error::invalid(format!("step {} does not work with these parameters: {}. Nothing was changed", p.step, x["why"].as_str().unwrap_or(""))));
    }
    Ok(answer(s, r, Some(p.step)))
}
/// `"shapes[2].size"`: set inside nested lists and objects; `null` removes.
pub(crate) fn set_path(v: &mut Value, path: &str, x: Value) -> Result<()> {
    let mut parts: Vec<String> = vec![];
    for a in path.split('.') {
        let mut b = a.split('[');
        parts.push(b.next().unwrap_or("").into());
        for i in b {
            parts.push(i.trim_end_matches(']').into());
        }
    }
    parts.retain(|p| !p.is_empty());
    let Some((last, way)) = parts.split_last() else { return Err(Error::invalid("empty path")) };
    let mut at = v;
    for (n, k) in way.iter().enumerate() {
        let here = parts[..=n].join(".");
        at = match at {
            Value::Array(a) => {
                let len = a.len();
                k.parse::<usize>().ok().and_then(|i| a.get_mut(i)).ok_or_else(|| Error::invalid(format!("{here}: there are {len} items, counted from 0")))?
            }
            Value::Object(o) => o.entry(k.clone()).or_insert_with(|| json!({})),
            _ => return Err(Error::invalid(format!("{here}: there is nothing inside"))),
        };
    }
    match at {
        Value::Array(a) => {
            let i: usize = last.parse().map_err(|_| Error::invalid(format!("{path}: a list needs a number, not \"{last}\"")))?;
            if x.is_null() && i < a.len() {
                a.remove(i);
            } else if i < a.len() {
                a[i] = x;
            } else if i == a.len() {
                a.push(x);
            } else {
                return Err(Error::invalid(format!("{path}: there are {} items, counted from 0", a.len())));
            }
        }
        Value::Object(o) => {
            if x.is_null() {
                o.shift_remove(last);
            } else {
                o.insert(last.clone(), x);
            }
        }
        _ => return Err(Error::invalid(format!("{path}: there is nothing inside"))),
    }
    Ok(())
}

/// Take steps out of the history, as if they had never happened; the rest is done again.
#[derive(Deserialize, JsonSchema)]
struct RemoveSteps {
    /// numbers from recipe.steps
    steps: Numbers,
}
fn remove(s: &mut Session, p: RemoveSteps) -> Result<Value> {
    let h = s.doc.history.clone();
    let out: IndexSet<usize> = p.steps.list().iter().map(|n| at(&h, *n)).collect::<Result<_>>()?;
    let first = *out.iter().min().ok_or_else(|| Error::invalid("\"steps\" is empty"))?;
    let mut gone = IndexMap::new();
    for i in &out {
        for (_, n) in &h.steps[*i].made {
            gone.insert(n.clone(), format!("step {} that made it was removed", h.folded + i + 1));
        }
    }
    let steps = h.steps.iter().enumerate().filter(|(i, _)| !out.contains(i)).map(|x| x.1.clone()).collect();
    let r = s.replay(first, steps, gone)?;
    Ok(answer(s, r, None))
}

/// Add a step in the middle of the history; everything after it is done again.
#[derive(Deserialize, JsonSchema)]
struct Insert {
    /// the new step comes before the one with this number
    before: usize,
    /// operator, like "object.add"
    op: String,
    params: Option<serde_json::Map<String, Value>>,
}
fn insert(s: &mut Session, p: Insert) -> Result<Value> {
    let h = s.doc.history.clone();
    let i = at(&h, p.before)?;
    if registry().get(&p.op)?.read_only {
        return Err(Error::invalid(format!("{} changes nothing, so it cannot be a step", p.op)));
    }
    let mut steps = h.steps.clone();
    steps.insert(i, Arc::new(Step { op: p.op, params: Value::Object(p.params.unwrap_or_default()), who: s.who.clone(), ..Default::default() }));
    let r = s.replay(i, steps, IndexMap::new())?;
    if let Some(x) = r.skipped.iter().find(|x| x["step"] == p.before) {
        return Err(Error::invalid(format!("the new step does not work there: {}. Nothing was changed", x["why"].as_str().unwrap_or(""))));
    }
    Ok(answer(s, r, Some(p.before)))
}

/// Move a step earlier or later; everything from there on is done again.
#[derive(Deserialize, JsonSchema)]
struct Move {
    step: usize,
    /// the number it should have afterwards
    to: usize,
}
fn mv(s: &mut Session, p: Move) -> Result<Value> {
    let h = s.doc.history.clone();
    let (i, j) = (at(&h, p.step)?, at(&h, p.to)?);
    let mut steps = h.steps.clone();
    let x = steps.remove(i);
    steps.insert(j, x);
    let r = s.replay(i.min(j), steps, IndexMap::new())?;
    Ok(answer(s, r, Some(p.to)))
}

/// Switch steps off without losing them, or on again. Good for "what if we had not done that?".
#[derive(Deserialize, JsonSchema)]
struct Disable {
    steps: Numbers,
    /// false = switch on again
    disable: Option<bool>,
}
fn disable(s: &mut Session, p: Disable) -> Result<Value> {
    let h = s.doc.history.clone();
    let mut steps = h.steps.clone();
    let mut first = usize::MAX;
    for n in p.steps.list() {
        let i = at(&h, *n)?;
        first = first.min(i);
        Arc::make_mut(&mut steps[i]).off = p.disable.unwrap_or(true);
    }
    if first == usize::MAX {
        return Err(Error::invalid("\"steps\" is empty"));
    }
    let r = s.replay(first, steps, IndexMap::new())?;
    Ok(answer(s, r, None))
}

/// Forget the older steps: they become part of the starting point, the file gets smaller. This happens by itself beyond 1000 steps or 8 MB of parameters.
#[derive(Deserialize, JsonSchema)]
struct Fold {
    /// how many of the last steps to keep (default 0)
    keep: Option<usize>,
}
fn fold(s: &mut Session, p: Fold) -> Result<Value> {
    let h = &s.doc.history;
    let n = h.steps.len().saturating_sub(p.keep.unwrap_or(0));
    if n > 0 && !h.snaps.iter().any(|x| x.0 == n) {
        // what it was like then
        let (now, steps) = (s.doc.clone(), h.steps[..n].to_vec());
        s.replay(n, steps, IndexMap::new())?;
        let then = std::mem::replace(&mut s.doc, now);
        let h = Arc::make_mut(&mut s.doc.history);
        h.snaps.push((n, Arc::new(then.bare())));
        h.snaps.sort_by_key(|x| x.0);
    }
    let h = Arc::make_mut(&mut s.doc.history);
    let done = if n == 0 { 0 } else { journal::fold(h, n) };
    Ok(json!({ "folded": done, "left": h.steps.len() }))
}

/// Change any data by JSON: only what is given changes. `{"data": {"objects": {"Cube": {"location": [0, 0, 2]}, "Old": null}}}`; `null` removes, `{"+": {...}}` makes a new datablock as files write it. Changes made by hand in the window are kept in the history in this form.
#[derive(Deserialize, JsonSchema)]
struct Patch {
    /// kind ("objects", "materials"...) -> name -> changes; "scene" -> changes
    data: Option<serde_json::Map<String, Value>>,
    /// {"active", "objects", "mode"}
    select: Option<Value>,
}
fn patch_data(s: &mut Session, p: Patch) -> Result<Value> {
    if let Some(d) = &p.data {
        patch::apply(&mut s.doc, d)?;
    }
    if let Some(v) = &p.select {
        patch::select(&mut s.doc, v)?;
    }
    Ok(json!({ "changed": p.data.map_or(0, |d| d.values().filter_map(|v| v.as_object()).map(|o| o.len()).sum::<usize>()) }))
}

// ================================================================ parametric assets

/// A parametric asset: steps with expressions, and the inputs they depend on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recipe {
    pub recipe: String,
    pub about: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub inputs: IndexMap<String, Input>,
    /// worked out from the inputs, in order
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub vars: IndexMap<String, Value>,
    /// what the answer says besides, mostly with a condition: `{"$if": "=slope > 45", "$value": "too steep to climb: {round(slope)} degrees"}`
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Value>,
    pub steps: Vec<Value>,
}
/// `1.2`, or `{"value": 1.2, "min": 0.4, "max": 3, "unit": "m"}`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Input {
    pub value: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// "m", "degrees", "count" (whole numbers), "color"
    #[serde(skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// the only values possible
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Value>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub about: String,
}
impl<'de> Deserialize<'de> for Input {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Full {
            value: Value,
            min: Option<f64>,
            max: Option<f64>,
            #[serde(default)]
            unit: String,
            #[serde(default)]
            options: Vec<Value>,
            #[serde(default)]
            about: String,
        }
        let v = Value::deserialize(d)?;
        if !v.is_object() {
            return Ok(Input { value: v, ..Default::default() });
        }
        let f: Full = serde_json::from_value(v).map_err(|e| serde::de::Error::custom(format!("an input is a value, or {{\"value\", \"min\", \"max\", \"unit\", \"options\", \"about\"}}: {e}")))?;
        Ok(Input { value: f.value, min: f.min, max: f.max, unit: f.unit, options: f.options, about: f.about })
    }
}
impl Input {
    pub fn is_whole(&self) -> bool {
        self.unit == "count"
    }
    pub fn is_color(&self) -> bool {
        self.unit == "color"
    }
    /// The value as it will be used, or what is wrong with it.
    fn check(&self, name: &str, v: &Value) -> Result<Value> {
        let unit = if ["count", "color", ""].contains(&&*self.unit) { String::new() } else { format!(" {}", self.unit) };
        if !self.options.is_empty() {
            return if self.options.contains(v) { Ok(v.clone()) } else { Err(Error::invalid(format!("{name} is one of {}, not {}", self.options.iter().map(file::compact).collect::<Vec<_>>().join(", "), file::compact(v)))) };
        }
        match &self.value {
            Value::Number(_) => {
                let x = v.as_f64().ok_or_else(|| Error::invalid(format!("{name} is a number{unit}, not {}", file::compact(v))))?;
                let x = if self.is_whole() { x.round() } else { x };
                if self.min.is_some_and(|m| x < m - 1e-9) || self.max.is_some_and(|m| x > m + 1e-9) {
                    let show = |m: Option<f64>| m.map_or("any".into(), |m| format!("{m}"));
                    return Err(Error::invalid(format!("{name} can be {} to {}{unit}, not {}", show(self.min), show(self.max), file::compact(v))));
                }
                Ok(if self.is_whole() { json!(x as i64) } else { v.clone() })
            }
            Value::Bool(_) => match v {
                Value::Bool(_) => Ok(v.clone()),
                _ => Err(Error::invalid(format!("{name} is true or false, not {}", file::compact(v)))),
            },
            _ if self.is_color() => color::parse_color(v).map(|_| v.clone()).map_err(|e| Error::invalid(format!("{name}: {e}"))),
            Value::String(_) if !v.is_string() => Err(Error::invalid(format!("{name} is a text, not {}", file::compact(v)))),
            _ => Ok(v.clone()),
        }
    }
}

macro_rules! built_in {
    ($($f:literal),* $(,)?) => { &[$(include_str!(concat!("../../recipes/", $f, ".json"))),*] };
}
const BUILT_IN: &[&str] = built_in![
    "barrel", "bed", "book", "bookshelf", "bottle", "bridge", "cactus", "car",
    "castle-tower", "chair", "crate", "door", "fence", "floor-lamp", "flower", "house",
    "mug", "mushroom", "pine-tree", "pocket-watch", "potted-plant", "rock", "rocket", "sofa", "spaceship",
    "stairs", "street-lamp", "sword", "table", "treasure-chest", "tree", "window",
    "axe", "bench", "cart", "coin", "dungeon-kit", "key", "lantern", "market-stall", "potion", "rocks", "sci-fi-crate", "sci-fi-door",
    "shield", "sign", "terminal", "torch", "traffic-cone", "village-kit", "well",
    "bearing", "bolt", "coil-spring", "crawler-track", "diesel-engine", "electric-motor", "gear", "hydraulic-cylinder", "pulley", "valve",
];

macro_rules! thumbs {
    ($($f:literal),* $(,)?) => { &[$(($f, include_bytes!(concat!("../../recipes/thumbs/", $f, ".jpg")))),*] };
}
const THUMBS: &[(&str, &[u8])] = thumbs![
    "axe", "barrel", "bed", "bench", "book", "bookshelf", "bottle", "bridge", "cactus", "car", "cart",
    "castle-tower", "chair", "coin", "crate", "door", "dungeon-kit", "fence", "floor-lamp", "flower",
    "house", "key", "lantern", "market-stall", "mug", "mushroom", "pine-tree", "pocket-watch", "potion",
    "potted-plant", "rock", "rocket", "rocks", "sci-fi-crate", "sci-fi-door", "shield", "sign", "sofa", "spaceship",
    "stairs", "street-lamp", "sword", "table", "terminal", "torch", "traffic-cone", "treasure-chest",
    "tree", "village-kit", "well", "window",
    "bearing", "bolt", "coil-spring", "crawler-track", "diesel-engine", "electric-motor", "gear", "hydraulic-cylinder", "pulley", "valve",
];
/// A small picture (JPEG) of a recipe that comes with Genga.
pub fn thumbnail(name: &str) -> Option<&'static [u8]> {
    let n = slug(name);
    THUMBS.iter().find(|t| t.0 == n).map(|t| t.1)
}
/// A picture of a recipe with its own values.
pub fn picture(s: &mut Session, r: &Recipe, width: u32, height: u32) -> image::RgbaImage {
    let o = |d: &Doc| pictures::Shot { width, height, samples: 32, focus: d.objects.iter().filter(|(_, o)| o.data.is_geometry()).map(|x| x.0.clone()).collect(), ..Default::default() };
    match inputs_of(r, &Default::default()).and_then(|i| build(r, &i, &r.recipe)) {
        Ok(d) => pictures::shot(s, &d, &o(&d)),
        Err(e) => {
            log::warn!("{}: {e}", r.recipe);
            image::RgbaImage::from_pixel(width, height, image::Rgba([60, 40, 40, 255]))
        }
    }
}
/// The recipe that an object or a part of it was made with: the asset's top object, the recipe, and
/// its inputs as they are now.
pub fn made_with(d: &Doc, object: &str) -> Option<(String, Recipe, serde_json::Map<String, Value>)> {
    let root = root_of(d, object).ok()?;
    let (r, _, i) = link_of(d, &root).ok()?;
    Some((root, r, i))
}

/// `~/.local/share/genga/recipes`, or `$GENGA_RECIPES`.
pub fn library_folder() -> PathBuf {
    if let Some(p) = std::env::var_os("GENGA_RECIPES") {
        return p.into();
    }
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    data.unwrap_or_else(std::env::temp_dir).join("genga/recipes")
}
fn slug(name: &str) -> String {
    let s: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    s.trim_matches('-').to_string()
}
fn built_ins() -> &'static [Arc<Recipe>] {
    static R: std::sync::OnceLock<Vec<Arc<Recipe>>> = std::sync::OnceLock::new();
    R.get_or_init(|| BUILT_IN.iter().map(|t| Arc::new(serde_json::from_str(t).expect("a recipe that comes with Genga"))).collect())
}
/// Your own recipes first, then those that come with Genga. The flag says "your own".
pub fn library() -> (Vec<(Arc<Recipe>, bool)>, Vec<String>) {
    let (mut out, mut bad) = (vec![], vec![]);
    let mut files: Vec<PathBuf> = std::fs::read_dir(library_folder()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    for f in files {
        match std::fs::read_to_string(&f).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Recipe>(&t).map_err(|e| e.to_string())) {
            Ok(r) if !r.recipe.is_empty() => out.push((Arc::new(r), true)),
            Ok(_) => bad.push(format!("{}: it has no \"recipe\" name", f.display())),
            Err(e) => bad.push(format!("{}: {e}", f.display())),
        }
    }
    for b in built_ins() {
        if !out.iter().any(|(r, _)| r.recipe.eq_ignore_ascii_case(&b.recipe)) {
            out.push((b.clone(), false));
        }
    }
    (out, bad)
}
/// A recipe by name: from the library, else one that came with the document.
pub(crate) fn find_recipe(d: &Doc, name: &str) -> Result<Arc<Recipe>> {
    let (all, _) = library();
    if let Some((r, _)) = all.iter().find(|(r, _)| r.recipe.eq_ignore_ascii_case(name) || slug(&r.recipe) == slug(name)) {
        return Ok(r.clone());
    }
    if let Some(v) = d.history.recipes.get(name) {
        return Ok(Arc::new(serde_json::from_value((**v).clone())?));
    }
    Err(Error::not_found("recipe", name, all.iter().map(|r| &*r.0.recipe).chain(d.history.recipes.keys().map(|k| &**k))))
}

/// All inputs with their values: the given ones checked, the others at their defaults.
pub(crate) fn inputs_of(r: &Recipe, given: &serde_json::Map<String, Value>) -> Result<serde_json::Map<String, Value>> {
    if let Some(bad) = given.keys().find(|k| !r.inputs.contains_key(*k)) {
        return Err(Error::invalid(format!("{}: {}", r.recipe, Error::not_found("input", bad, r.inputs.keys().map(|k| &**k)))));
    }
    r.inputs.iter().map(|(k, i)| Ok((k.clone(), match given.get(k) { Some(v) if !v.is_null() => i.check(k, v)?, _ => i.value.clone() }))).collect()
}

thread_local!(static NESTED: Cell<u32> = const { Cell::new(0) });

/// Do the steps in an empty document. Everything is a child of one object (or is one object) called `name`.
pub fn build(r: &Recipe, inputs: &serde_json::Map<String, Value>, name: &str) -> Result<Doc> {
    let ctx = |e: Error| Error::invalid(format!("recipe {}: {e}", r.recipe));
    let vars = work_out(&r.vars, inputs.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).map_err(ctx)?;
    if NESTED.get() >= 6 {
        return Err(Error::invalid(format!("recipe {} uses itself", r.recipe)));
    }
    let mut s = Session::with(Doc::empty());
    s.recording = false;
    NESTED.set(NESTED.get() + 1);
    let done = run_steps(&mut s, &r.steps, &vars).map_err(ctx);
    NESTED.set(NESTED.get() - 1);
    done?;
    let mut d = s.doc;
    d.worlds.clear();
    d.scene = Default::default();
    d.selection = Default::default();
    d.history = Default::default();
    d.purge();
    let roots: Vec<String> = d.objects.iter().filter(|(_, o)| o.parent.is_none()).map(|(n, _)| n.clone()).collect();
    if roots.is_empty() {
        return Err(Error::invalid(format!("recipe {} makes no objects", r.recipe)));
    }
    let plain = Object::default();
    let alone = d.objects.len() == 1 && {
        let o = &d.objects[0];
        o.location == plain.location && o.rotation_euler == plain.rotation_euler && o.scale == plain.scale
    };
    // parts are called after the whole: "Table Top"
    let mut names: IndexMap<(Kind, String), String> = IndexMap::new();
    for k in [Kind::Object, Kind::Mesh, Kind::Curve, Kind::Text, Kind::Light, Kind::Camera, Kind::Armature, Kind::Collection] {
        for n in d.names(k) {
            names.insert((k, n.into()), if alone { name.into() } else { format!("{name} {n}") });
        }
    }
    let mut out = d.clone();
    out.visit_refs(&mut |k, r| {
        if let Some(n) = r.as_ref().and_then(|r| names.get(&(k, r.clone()))) {
            *r = Some(n.clone());
        }
    });
    let mut e = Doc { materials: out.materials.clone(), node_groups: out.node_groups.clone(), images: out.images.clone(), sounds: out.sounds.clone(), actions: out.actions.clone(), ..Default::default() };
    for ((k, old), new) in &names {
        e.copy_block_as(&out, *k, old, new);
    }
    let link = |o: &mut Object, part: &str| {
        o.props.insert("recipe_part".into(), json!(part));
    };
    if !alone {
        for n in &roots {
            let o = e.object_mut(&names[&(Kind::Object, n.clone())])?;
            o.parent = Some(name.into());
        }
        let size = e.objects.len();
        e.objects.insert(name.into(), Arc::new(Object { empty_display_size: 0.25, ..Default::default() }));
        e.objects.move_index(size, 0);
        for n in out.objects.keys() {
            link(e.object_mut(&names[&(Kind::Object, n.clone())])?, n);
        }
    }
    e.object_mut(name)?.props.insert("recipe".into(), json!({ "name": r.recipe, "inputs": inputs }));
    Ok(e)
}
/// Where an operator wants a number, a text is an expression even without `=`.
fn numbers_from_text(v: &Value, schema: &Value, vars: &Vars) -> Result<Value> {
    fn is(schema: &Value, t: &[&str]) -> bool {
        match &schema["type"] {
            Value::String(s) => t.contains(&&**s),
            Value::Array(a) => a.iter().any(|s| s.as_str().is_some_and(|s| t.contains(&s))),
            _ => false,
        }
    }
    Ok(match v {
        Value::String(s) if !s.starts_with('=') && is(schema, &["number", "integer"]) && !is(schema, &["string"]) => expr::eval(s, vars)?,
        Value::Array(a) if schema["items"].is_object() => Value::Array(a.iter().map(|x| numbers_from_text(x, &schema["items"], vars)).collect::<Result<_>>()?),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| Ok((k.clone(), numbers_from_text(x, &schema["properties"][k], vars)?))).collect::<Result<_>>()?),
        v => v.clone(),
    })
}

/// Materials and images that the document has already are used instead of new copies.
pub(crate) fn share_looks(d: &Doc, new: &mut Doc) {
    for k in [Kind::Image, Kind::NodeGroup, Kind::Material] {
        for n in new.names(k).into_iter().map(String::from).collect::<Vec<_>>() {
            let stem = |x: &str| x == n || x.strip_prefix(&*n).is_some_and(|r| r.len() == 4 && r.starts_with('.'));
            let hit = d.names(k).into_iter().find(|x| {
                if !stem(x) {
                    return false;
                }
                let mut one = Doc::default();
                one.copy_block_as(d, k, x, &n);
                one.same_block(new, k, &n)
            });
            if let Some(h) = hit.map(String::from) {
                new.detach(k, &n);
                if h != n {
                    new.visit_refs(&mut |kind, r| {
                        if kind == k && r.as_deref() == Some(&*n) {
                            *r = Some(h.clone());
                        }
                    });
                }
            }
        }
    }
}
/// Do several steps as one, written like those of a recipe: values may be expressions, `$repeat` makes many. `{"vars": {"n": 12}, "steps": [{"$repeat": {"i": "=n"}, "op": "object.add", "params": {"type": "cube", "size": 0.4, "location": ["=2 * cos(i * 360 / n)", "=2 * sin(i * 360 / n)", 0]}}]}`
#[derive(Deserialize, JsonSchema)]
struct Do {
    /// {"op", "params"} each, with `$repeat`, `$if`, `$let` where needed
    steps: Vec<Value>,
    /// name -> value or expression, worked out in order
    #[serde(default)]
    vars: serde_json::Map<String, Value>,
}
fn do_steps(s: &mut Session, p: Do) -> Result<Value> {
    let vars = work_out(&p.vars.into_iter().collect(), Vars::new())?;
    let before: IndexSet<String> = s.doc.objects.keys().cloned().collect();
    let ran = run_steps(s, &p.steps, &vars)?;
    let new: Vec<&String> = s.doc.objects.keys().filter(|n| !before.contains(*n)).collect();
    let mut v = json!({ "ran": ran });
    if !new.is_empty() {
        v["made"] = if new.len() > 40 { json!(new.len()) } else { json!(new) };
    }
    Ok(v)
}
fn work_out(given: &IndexMap<String, Value>, mut vars: Vars) -> Result<Vars> {
    for (k, v) in given {
        let v = match v {
            // a bare expression is fine here
            Value::String(s) if !s.starts_with('=') => expr::eval(s, &vars),
            v => expr::fill(v, &vars),
        };
        vars.insert(k.clone(), v.map_err(|e| Error::invalid(format!("\"{k}\": {e}")))?);
    }
    Ok(vars)
}
fn run_steps(s: &mut Session, steps: &[Value], vars: &Vars) -> Result<usize> {
    let mut n = 0;
    for (i, step) in steps.iter().enumerate() {
        let op = step["op"].as_str().ok_or_else(|| Error::invalid(format!("step {}: it needs an \"op\"", i + 1)))?;
        let schema = &registry().get(op)?.schema;
        let none = json!({});
        expr::each(step, vars, &mut |step, vars| {
            let params = numbers_from_text(step.get("params").unwrap_or(&none), schema, vars).and_then(|p| expr::fill(&p, vars));
            n += 1;
            params.and_then(|p| s.call(op, p)).map(drop)
        })
        .map_err(|e| Error::invalid(format!("step {} ({op}): {e}", i + 1)))?;
    }
    Ok(n)
}
/// Keep the recipe in the document, so that the file is complete without the library.
fn embed(s: &mut Session, r: &Recipe) -> Result<String> {
    let v = Arc::new(serde_json::to_value(r)?);
    let have = &s.doc.history.recipes;
    if let Some((k, _)) = have.iter().find(|(_, x)| **x == v) {
        return Ok(k.clone());
    }
    let key = unique_name(&r.recipe, |n| have.contains_key(n));
    Arc::make_mut(&mut s.doc.history).recipes.insert(key.clone(), v);
    Ok(key)
}

/// What the recipe has to say about these inputs.
fn say(s: &mut Session, r: &Recipe, inputs: &serde_json::Map<String, Value>) -> Result<()> {
    if r.notes.is_empty() { return Ok(()) }
    let vars = work_out(&r.vars, inputs.iter().map(|(k, v)| (k.clone(), v.clone())).collect())?;
    let said = expr::fill(&Value::Array(r.notes.clone()), &vars).map_err(|e| Error::invalid(format!("recipe {}, notes: {e}", r.recipe)))?;
    said.as_array().into_iter().flatten().filter_map(|x| x.as_str()).for_each(|x| s.note(x));
    Ok(())
}

/// Place a parametric asset: `{"name": "Table", "width": 1.8, "shape": "round", "location": [2, 0, 0]}`. The inputs stay adjustable (recipe.set). See recipe.list for what there is and recipe.info for the inputs.
#[derive(Deserialize, JsonSchema)]
struct Run {
    /// recipe
    name: String,
    /// name of the new object
    #[serde(rename = "as", alias = "called")]
    called: Option<String>,
    location: Option<Xyz>,
    /// degrees
    rotation: Option<Xyz>,
    scale: Option<Xyz>,
    parent: Option<String>,
    collection: Option<String>,
    /// values for the recipe's inputs; can also be given directly next to `name`, unless a name is taken here
    #[serde(default)]
    inputs: serde_json::Map<String, Value>,
    #[serde(flatten)]
    more: serde_json::Map<String, Value>,
}
fn run(s: &mut Session, p: Run) -> Result<Value> {
    let r = find_recipe(&s.doc, &p.name)?;
    let mut given = p.more;
    given.extend(p.inputs);
    let inputs = inputs_of(&r, &given)?;
    let base = p.called.as_deref().unwrap_or(&r.recipe);
    let name = unique_name(base, |n| s.doc.objects.contains_key(n));
    let mut new = build(&r, &inputs, &name)?;
    let key = embed(s, &r)?;
    new.object_mut(&name)?.props["recipe"]["name"] = json!(key);
    share_looks(&s.doc, &mut new);
    let n = new.objects.len();
    let map = s.doc.append(&new);
    let root = map[&name].clone();
    {
        let cursor = s.doc.scene.cursor_location;
        let o = s.doc.object_mut(&root)?;
        o.location = p.location.map_or(cursor, |l| l.0);
        o.rotation_euler = p.rotation.map_or(Vec3::ZERO, |r| r.0.map(f32::to_radians));
        o.scale = p.scale.map_or(Vec3::ONE, |x| x.0);
    }
    if let Some(c) = &p.collection {
        s.sub("collection.link", json!({ "collection": c, "objects": map.values().collect::<Vec<_>>() }))?;
    }
    if let Some(q) = &p.parent {
        set_parent(s, &root, q, None, true)?;
    }
    super::file::select(s, std::slice::from_ref(&root));
    let mut v = places(s, &[root]);
    if n > 1 {
        v["parts"] = json!(n - 1);
    }
    say(s, &r, &inputs)?;
    let set: serde_json::Map<String, Value> = inputs.into_iter().collect();
    v["inputs"] = Value::Object(set);
    Ok(v)
}

/// The recipe object that `name` is, or is a part of.
pub(crate) fn root_of(d: &Doc, name: &str) -> Result<String> {
    let mut n = name.to_string();
    for _ in 0..64 {
        let o = d.object(&n)?;
        if o.props.get("recipe").is_some_and(|r| r.is_object()) {
            return Ok(n);
        }
        match &o.parent {
            Some(p) => n = p.clone(),
            None => break,
        }
    }
    Err(Error::invalid(format!("\"{name}\" was not made with recipe.run, or was unlinked")))
}
/// The recipe and the inputs of an object.
pub(crate) fn link_of(d: &Doc, root: &str) -> Result<(Recipe, String, serde_json::Map<String, Value>)> {
    let l = &d.object(root)?.props["recipe"];
    let key = l["name"].as_str().unwrap_or("").to_string();
    let r = match d.history.recipes.get(&key) {
        Some(v) => serde_json::from_value((**v).clone())?,
        None => (*find_recipe(d, &key)?).clone(),
    };
    Ok((r, key, l["inputs"].as_object().cloned().unwrap_or_default()))
}

/// Change inputs of assets placed with recipe.run; they are rebuilt where they stand. Moves, materials and settings that you changed on single parts are kept.
#[derive(Deserialize, JsonSchema)]
struct SetInputs {
    /// assets or parts of them; default: the selection
    objects: Option<Names>,
    /// new values, others stay; can also be given directly next to `objects`
    #[serde(default)]
    inputs: serde_json::Map<String, Value>,
    #[serde(flatten)]
    more: serde_json::Map<String, Value>,
}
fn set(s: &mut Session, p: SetInputs) -> Result<Value> {
    let mut given = p.more;
    given.extend(p.inputs);
    let mut roots = IndexSet::new();
    for n in s.targets(p.objects.as_ref())? {
        roots.insert(root_of(&s.doc, &n)?);
    }
    let roots: Vec<String> = roots.into_iter().collect();
    let mut inputs = Value::Null;
    for r in &roots {
        let new = rebuild(s, r, &given)?;
        let recipe = link_of(&s.doc, r)?.0;
        say(s, &recipe, &new)?;
        inputs = Value::Object(new);
    }
    super::file::select(s, &roots);
    let mut v = places(s, &roots);
    if roots.len() == 1 {
        v["inputs"] = inputs;
    }
    Ok(v)
}
/// Make an asset again with some inputs changed. What was changed by hand since it was made is found
/// by making it with the old inputs too, and put on top.
pub(crate) fn rebuild(s: &mut Session, root: &str, given: &serde_json::Map<String, Value>) -> Result<serde_json::Map<String, Value>> {
    let (r, key, old) = link_of(&s.doc, root)?;
    let was: serde_json::Map<String, Value> = old.into_iter().filter(|(k, _)| r.inputs.contains_key(k)).collect();
    let mut now = was.clone();
    now.extend(given.iter().map(|(k, v)| (k.clone(), v.clone())));
    let (was, now) = (inputs_of(&r, &was)?, inputs_of(&r, &now)?);
    let base = build(&r, &was, root)?;
    let mut new = build(&r, &now, root)?;

    let d = &mut s.doc;
    let part = |o: &Object| o.props.get("recipe_part").and_then(|p| p.as_str()).map(String::from);
    let mine: Vec<String> = d.with_descendants(root).into_iter().filter(|n| n == root || part(&d.objects[n]).is_some()).filter(|n| n == root || root_of(d, n).is_ok_and(|x| x == root)).collect();
    // by the part's own name, whatever it is called now
    let find = |doc: &Doc, p: &Option<String>| match p {
        None => Some(root.to_string()),
        Some(_) => doc.objects.iter().find(|(_, o)| part(o) == *p).map(|x| x.0.clone()),
    };
    let mut lost = vec![];
    let mut called: IndexMap<String, String> = IndexMap::new();
    for n in &mine {
        let o = d.objects[n].clone();
        let p = part(&o);
        let (Some(b), Some(w)) = (find(&base, &p), find(&new, &p)) else { continue };
        if w != *n {
            called.insert(w.clone(), n.clone());
        }
        // settings of the object itself
        let mut a = d.to_value(Kind::Object, n)?;
        let mut c = base.to_value(Kind::Object, &b)?;
        for v in [&mut a, &mut c] {
            let m = v.as_object_mut().unwrap();
            // materials added with a new number are not a change by hand
            ["type", "data", "parent"].iter().for_each(|k| _ = m.shift_remove(*k));
        }
        if a["props"]["recipe"].is_object() {
            a["props"]["recipe"] = c["props"]["recipe"].clone();
        }
        let patch = patch::changed(&c, &a);
        let is_root_empty = n == root && o.data == ObjectData::Empty;
        if let Some(q) = patch {
            let mut v = new.to_value(Kind::Object, &w)?;
            patch::merge(&mut v, &q);
            new.set_value(Kind::Object, &w, v)?;
        }
        if is_root_empty {
            continue;
        }
        // a mesh that was edited or given another material by hand
        if let (ObjectData::Mesh(m), ObjectData::Mesh(bm), ObjectData::Mesh(nm)) = (&o.data, &base.objects[&b].data, &new.objects[&w].data.clone()) {
            let (Some(m), Some(bm)) = (d.meshes.get(m), base.meshes.get(bm)) else { continue };
            let bare = |x: &Mesh| Mesh { materials: vec![], ..x.clone() };
            if !patch::same_mesh(&bare(m), &bare(bm)) {
                if new.meshes.get(nm).is_some_and(|x| patch::same_mesh(&bare(x), &bare(bm))) {
                    new.meshes.insert(nm.clone(), m.clone());
                } else {
                    lost.push(n.clone());
                }
            }
            let stem = |x: &Option<String>| x.as_ref().map(|x| x.rsplit_once('.').filter(|(_, e)| e.len() == 3 && e.bytes().all(|b| b.is_ascii_digit())).map_or(x.clone(), |x| x.0.to_string()));
            let slots: Vec<Option<String>> = (0..m.materials.len()).map(|i| if stem(&m.materials[i]) != bm.materials.get(i).and_then(stem) { Some(m.materials[i].clone()) } else { None }).map(|x| x.flatten()).collect();
            if slots.iter().any(|x| x.is_some()) {
                let x = new.mesh_mut(nm)?;
                for (i, k) in slots.into_iter().enumerate().filter(|x| x.1.is_some()) {
                    if i < x.materials.len() { x.materials[i] = k } else { x.materials.push(k) }
                }
            }
        }
    }
    for n in lost {
        s.note(format!("\"{n}\" was edited by hand; its shape was made again from the recipe"));
    }
    let d = &mut s.doc;
    for (w, n) in &called {
        if !new.objects.contains_key(n) {
            new.rename(Kind::Object, w, n)?;
        }
    }
    new.object_mut(root)?.props["recipe"] = json!({ "name": key, "inputs": now });
    let groups: Vec<String> = d.collections_of(root).map(String::from).collect();
    let place = d.objects[root].clone();
    let first = d.objects.get_index_of(root).unwrap_or(0);
    // things of yours that hang on the asset stay
    let others: Vec<(String, Option<String>)> = d.objects.iter().filter(|(n, o)| !mine.contains(n) && o.parent.as_ref().is_some_and(|p| mine.contains(p))).map(|(n, o)| (n.clone(), o.parent.clone())).collect();
    let data = |o: &Object| o.data.name().map(String::from);
    let before: IndexSet<(Kind, String)> = d.orphans().into_iter().collect();
    for n in &mine {
        d.detach(Kind::Object, n);
    }
    let _ = data;
    for (k, n) in d.orphans() {
        if !before.contains(&(k, n.clone())) && !matches!(k, Kind::World | Kind::Action | Kind::Sound) {
            d.detach(k, &n);
        }
    }
    share_looks(d, &mut new);
    {
        let o = new.object_mut(root)?;
        o.parent = place.parent.clone();
        o.parent_bone = place.parent_bone.clone();
        o.matrix_parent_inverse = place.matrix_parent_inverse;
    }
    let count = d.objects.len();
    let map = d.append(&new);
    for i in 0..map.len() {
        d.objects.move_index(count + i, first + i);
    }
    for g in groups {
        let c = d.collection_mut(&g)?;
        c.objects.retain(|o| !mine.contains(o));
        c.objects.extend(map.values().cloned());
    }
    let mut fixed = vec![];
    for c in d.collections.values_mut() {
        if c.objects.iter().any(|o| mine.contains(o) && !map.values().any(|v| v == o)) {
            fixed.push(());
            Arc::make_mut(c).objects.retain(|o| !mine.contains(o) || map.values().any(|v| v == o));
        }
    }
    for (n, p) in others {
        if !p.as_ref().is_some_and(|p| d.objects.contains_key(p)) {
            d.object_mut(&n)?.parent = Some(root.into());
        }
    }
    Ok(now)
}

/// Make assets independent of their recipe: they stay as they are, as plain objects.
#[derive(Deserialize, JsonSchema)]
struct Unlink {
    objects: Option<Names>,
}
fn unlink(s: &mut Session, p: Unlink) -> Result<Value> {
    let mut out = vec![];
    for n in s.targets(p.objects.as_ref())? {
        let Ok(root) = root_of(&s.doc, &n) else { continue };
        for n in s.doc.with_descendants(&root) {
            let o = s.doc.object_mut(&n)?;
            o.props.shift_remove("recipe");
            o.props.shift_remove("recipe_part");
        }
        out.push(root);
    }
    if out.is_empty() {
        return Err(Error::invalid("none of these was made with recipe.run"));
    }
    Ok(json!({ "unlinked": out }))
}

/// The library of parametric assets: chairs, trees, houses, vehicles... and your own.
#[derive(Deserialize, JsonSchema)]
struct List {
    /// words that the name, description or tags must have
    search: Option<String>,
}
fn list(s: &mut Session, p: List) -> Result<Value> {
    let (all, bad) = library();
    bad.into_iter().for_each(|b| s.note(b));
    let words: Vec<String> = p.search.iter().flat_map(|s| s.to_lowercase().split_whitespace().map(String::from).collect::<Vec<_>>()).collect();
    let hits: Vec<Value> = all
        .iter()
        .filter(|(r, _)| {
            let t = format!("{} {} {}", r.recipe, r.about, r.tags.join(" ")).to_lowercase();
            words.iter().all(|w| t.contains(w.trim_end_matches('s')))
        })
        .map(|(r, own)| {
            let mut v = json!({ "name": r.recipe, "about": r.about, "inputs": r.inputs.keys().collect::<Vec<_>>() });
            if *own {
                v["yours"] = json!(true);
            }
            v
        })
        .collect();
    if hits.is_empty() && p.search.is_some() {
        s.note(format!("nothing fits; there are: {}", all.iter().map(|r| &*r.0.recipe).collect::<Vec<_>>().join(", ")));
    }
    Ok(json!({ "recipes": hits }))
}

/// The inputs of a recipe with their ranges, or of an asset in the scene with their present values.
#[derive(Deserialize, JsonSchema)]
struct Info {
    /// recipe name
    name: Option<String>,
    /// or an object made with a recipe
    object: Option<String>,
    /// the steps too, as a starting point for a recipe of your own
    #[serde(default)]
    steps: bool,
}
fn info(s: &mut Session, p: Info) -> Result<Value> {
    let (r, now) = match (&p.name, &p.object) {
        (Some(n), None) => (find_recipe(&s.doc, n)?, None),
        (None, o) => {
            let root = root_of(&s.doc, &s.target(o.as_deref())?)?;
            let (r, _, i) = link_of(&s.doc, &root)?;
            (Arc::new(r), Some((root, i)))
        }
        _ => return Err(Error::invalid("give \"name\" (a recipe) or \"object\", not both")),
    };
    let mut v = json!({ "name": r.recipe, "about": r.about, "inputs": r.inputs });
    if let Some((root, i)) = now {
        v["object"] = json!(root);
        for (k, x) in i {
            if r.inputs.contains_key(&k) {
                v["inputs"][k]["value"] = x;
            }
        }
    }
    if p.steps {
        v["vars"] = json!(r.vars);
        v["steps"] = json!(r.steps);
    }
    Ok(v)
}

/// Save steps as a reusable parametric asset in your library.
///
/// Write numbers as expressions of the inputs: `{"name": "Stool", "inputs": {"height": {"value": 0.5, "min": 0.3, "max": 0.9, "unit": "m"}}, "vars": {"leg": "=height - 0.04"}, "steps": [{"op": "object.add", "params": {"type": "cylinder", "name": "Seat", "size": [0.35, 0.35, 0.04], "location": [0, 0, "=height - 0.02"]}}, {"$repeat": {"i": 3}, "op": "object.add", "params": {"type": "cylinder", "name": "Leg", "size": [0.03, 0.03, "=leg"], "location": ["=0.12 * cos(i * 120)", "=0.12 * sin(i * 120)", "=leg / 2"]}}]}`. Steps can be numbers from recipe.steps instead. The recipe is tried with all inputs at their smallest and largest values before it is saved.
#[derive(Deserialize, JsonSchema)]
struct Save {
    name: String,
    /// what it is, for searching
    about: Option<String>,
    tags: Option<Vec<String>>,
    /// {"op", "params"} each, with `$repeat`, `$if`, `$let` where needed (also in lists inside params; `$value` for items that are numbers or lists); or step numbers of this document's history
    steps: Vec<Value>,
    /// name -> value, or {"value", "min", "max", "unit": "m"|"degrees"|"count"|"color", "options", "about", "sets"}. `sets`: places in steps taken from the history that get the value, like "1.size[0]" (first step)
    #[serde(default)]
    inputs: serde_json::Map<String, Value>,
    /// name -> expression, worked out in order
    #[serde(default)]
    vars: serde_json::Map<String, Value>,
    /// what recipe.run says besides: texts, or {"$if": "=slope > 45", "$value": "too steep to climb: {round(slope)} degrees"}
    #[serde(default)]
    notes: Vec<Value>,
    /// replace a recipe of yours with the same name
    #[serde(default)]
    overwrite: bool,
}
fn save(s: &mut Session, p: Save) -> Result<Value> {
    if slug(&p.name).is_empty() {
        return Err(Error::invalid("the name needs letters"));
    }
    let h = s.doc.history.clone();
    let mut steps = vec![];
    for x in p.steps {
        steps.push(match x.as_u64() {
            Some(n) => {
                let t = &h.steps[at(&h, n as usize)?];
                json!({ "op": t.op, "params": t.params })
            }
            None => x,
        });
    }
    let mut inputs: IndexMap<String, Input> = IndexMap::new();
    for (k, mut v) in p.inputs {
        if !k.starts_with(|c: char| c.is_alphabetic()) || !k.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return Err(Error::invalid(format!("input \"{k}\": use letters, digits and _ only, it is used in expressions")));
        }
        for place in v.as_object_mut().and_then(|o| o.shift_remove("sets")).iter().flat_map(|x| x.as_array().cloned().unwrap_or(vec![x.clone()])) {
            let place = place.as_str().unwrap_or("").to_string();
            let (n, path) = place.split_once('.').and_then(|(n, p)| Some((n.parse::<usize>().ok()?, p))).ok_or_else(|| Error::invalid(format!("sets: \"{place}\" is not like \"1.size[0]\"")))?;
            let step = n.checked_sub(1).and_then(|i| steps.get_mut(i)).ok_or_else(|| Error::invalid(format!("sets: there is no step {n} in this recipe")))?;
            set_path(&mut step["params"], path, json!(format!("={k}")))?;
        }
        inputs.insert(k.clone(), serde_json::from_value(v).map_err(|e| Error::invalid(format!("input \"{k}\": {e}")))?);
    }
    let r = Recipe { recipe: p.name.clone(), about: p.about.unwrap_or_default(), tags: p.tags.unwrap_or_default(), inputs, vars: p.vars.into_iter().collect(), notes: p.notes, steps };
    for (what, ends) in extremes(&r) {
        build(&r, &ends, "Test").map_err(|e| Error::invalid(format!("with {what}: {e}. Nothing was saved")))?;
    }
    let dir = library_folder();
    let path = dir.join(slug(&p.name) + ".json");
    if path.exists() && !p.overwrite {
        return Err(Error::invalid(format!("you have a recipe \"{}\" already; pass \"overwrite\": true to replace it", p.name)));
    }
    std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
    std::fs::write(&path, file::pretty(&serde_json::to_value(&r)?) + "\n").map_err(|e| Error::io(&path, e))?;
    Ok(json!({ "name": r.recipe, "path": path, "inputs": r.inputs.keys().collect::<Vec<_>>() }))
}
/// Inputs to try a recipe with: the defaults, everything small, everything large, each option.
pub fn extremes(r: &Recipe) -> Vec<(String, serde_json::Map<String, Value>)> {
    let with = |f: &dyn Fn(&Input) -> Value| r.inputs.iter().map(|(k, i)| (k.clone(), f(i))).collect::<serde_json::Map<_, _>>();
    let end = |i: &Input, big: bool| match (&i.value, if big { i.max } else { i.min }) {
        (Value::Number(_), Some(x)) => json!(x),
        (Value::Bool(_), _) => json!(big),
        _ if !i.options.is_empty() => i.options[if big { i.options.len() - 1 } else { 0 }].clone(),
        _ => i.value.clone(),
    };
    let end = |i: &Input, big: bool| i.check("", &end(i, big)).unwrap_or_else(|_| i.value.clone());
    let mut out = vec![("the default values".to_string(), with(&|i| i.value.clone())), ("the smallest values".into(), with(&|i| end(i, false))), ("the largest values".into(), with(&|i| end(i, true)))];
    for (k, i) in &r.inputs {
        for o in &i.options {
            if *o != i.value {
                let mut v = with(&|i| i.value.clone());
                v.insert(k.clone(), o.clone());
                out.push((format!("{k} {}", file::compact(o)), v));
            }
        }
    }
    out
}

/// Delete a recipe from your library. Assets made with it keep working.
#[derive(Deserialize, JsonSchema)]
struct Delete {
    name: String,
}
fn delete(_: &mut Session, p: Delete) -> Result<Value> {
    let path = library_folder().join(slug(&p.name) + ".json");
    if !path.exists() {
        let own: Vec<String> = library().0.into_iter().filter(|r| r.1).map(|r| r.0.recipe.clone()).collect();
        if built_ins().iter().any(|b| b.recipe.eq_ignore_ascii_case(&p.name)) {
            return Err(Error::invalid(format!("\"{}\" comes with Genga and cannot be deleted", p.name)));
        }
        return Err(Error::not_found("recipe of yours", &p.name, own.iter().map(|s| &**s)));
    }
    std::fs::remove_file(&path).map_err(|e| Error::io(&path, e))?;
    Ok(json!({ "deleted": path }))
}

pub(crate) fn register(r: &mut Registry) {
    r.op("recipe.steps", steps).read_only();
    r.op("recipe.change", change);
    r.op("recipe.insert", insert);
    r.op("recipe.remove", remove);
    r.op("recipe.move", mv);
    r.op("recipe.disable", disable);
    r.op("recipe.fold", fold);
    r.op("recipe.list", list).read_only();
    r.op("recipe.info", info).read_only();
    r.op("recipe.do", do_steps);
    r.op("recipe.run", run);
    r.op("recipe.set", set);
    r.op("recipe.unlink", unlink);
    r.op("recipe.save", save).read_only();
    r.op("recipe.delete", delete).read_only();
    r.op("data.patch", patch_data);
}
