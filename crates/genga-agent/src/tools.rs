//! The tools agents call. Few and strong: operators are run through `genga_run` and found with
//! `genga_help`, everything else is looking and rendering.

use crate::{autosave, forgive, gpu, guide, jobs, look, paths, progress};
use genga_core::*;
use genga_ops::{Names, Reply, Session, registry};
use serde::{Deserialize, de::DeserializeOwned};
use std::{path::Path, sync::Mutex};

pub use crate::forgive::step;

/// What a tool gives back: text and pictures (PNG or JPEG files in memory).
#[derive(Clone, Debug, Default)]
pub struct Answer {
    pub text: String,
    pub images: Vec<Vec<u8>>,
}
impl From<String> for Answer {
    fn from(text: String) -> Answer {
        Answer { text, images: vec![] }
    }
}

/// What a tool works on.
pub struct Desk<'a> {
    pub session: &'a mut Session,
    pub python: &'a mut genga_py::Python,
}

/// How to work, for the client's system prompt.
pub const INSTRUCTIONS: &str = "Genga is a 3D suite like Blender: modeling, materials, light, animation, characters, ray-traced and anime rendering, films. You work on one open document; if the user has the Genga window open it is theirs, and they watch; for something of your own begin with genga_scene {\"use\": \"own\"}.
How to work: 1. genga_scene shows what is there. 2. genga_run runs many operators in one call, all or nothing; send a whole part of the scene at once, and ask for a picture with `look`. 3. Look at every picture critically: is it what was asked for, does anything float, overlap, hide or fall out of the frame? Correct and look again. 4. genga_render or genga_film makes the final file. Save with the operator file.save {\"path\": \"x.genga\"}.
Metres, Z up, front is -Y, angles in degrees, frames start at 1. A cube of size 1 at height 0.5 stands on the ground. Give things names and use the names. Prefer place.on, place.drop, place.ring, camera.frame and light.rig to computing coordinates.
Do not guess operator names or parameters: genga_help {\"query\": \"what you want\"} finds them, genga_help {\"topic\": \"start\"} is the short guide.";

/// The tools as MCP describes them.
pub fn list() -> &'static [Value] {
    static L: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    L.get_or_init(|| {
        let look = json!({ "description": "also return a picture of the result: true (the camera view), a view (\"sheet\", \"front\", ...) or the parameters of genga_look" });
        let tool = |name: &str, title: &str, about: &str, props: Value, required: &[&str], hints: Value| {
            let mut schema = json!({ "type": "object", "properties": props, "additionalProperties": false });
            if !required.is_empty() {
                schema["required"] = json!(required);
            }
            let mut a = json!({ "title": title, "openWorldHint": false });
            a.as_object_mut().unwrap().extend(hints.as_object().unwrap().clone());
            json!({ "name": name, "title": title, "description": about, "inputSchema": schema, "annotations": a })
        };
        let reads = json!({ "readOnlyHint": true, "idempotentHint": true });
        let writes_files = json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true });
        vec![
            tool("genga_help", "Find operators and guides", "Find out how to do something. Without parameters: all operators by subject. Use it before the first call of an operator you do not know.", json!({
                "query": { "type": "string", "description": "words for what you want: \"round the edges\", \"sunset sky\", \"follow a path\"" },
                "operator": { "type": ["string", "array"], "items": { "type": "string" }, "description": "one or several operators: their parameters, defaults and an example" },
                "topic": { "type": "string", "description": format!("read a guide: {}. \"materials#Glass\" gives one part", guide::GUIDES.iter().map(|g| g.0).collect::<Vec<_>>().join(", ")) },
            }), &[], reads.clone()),
            tool("genga_run", "Change the scene", "Run operators in order, as one undo step. All or nothing: if a step fails nothing is changed, and the error says which step and how to fix it. Send many steps at once.\nExample: {\"ops\": [{\"op\": \"object.add\", \"type\": \"cube\", \"name\": \"Table\", \"size\": [1.6, 0.9, 0.74], \"location\": [0, 0, 0.37]}, {\"op\": \"material.add\", \"preset\": \"wood\", \"objects\": \"Table\"}, {\"op\": \"object.add\", \"type\": \"sphere\", \"name\": \"Ball\", \"size\": 0.2, \"color\": \"#d33\"}, {\"op\": \"place.on\", \"objects\": \"Ball\", \"target\": \"Table\"}, {\"op\": \"light.rig\", \"preset\": \"studio\"}, {\"op\": \"camera.frame\", \"direction\": \"three_quarter\"}], \"look\": true}", json!({
                "ops": { "type": "array", "description": "steps: {\"op\": name, ...its parameters}", "items": { "type": "object", "properties": { "op": { "type": "string", "description": "for example \"object.add\"" } }, "required": ["op"], "additionalProperties": true } },
                "fix": { "type": "object", "description": "after a failed call: only the corrected steps by number, {\"3\": {\"op\": ...}} (null drops a step); the others are taken from the failed call", "additionalProperties": true },
                "look": look,
                "full": { "type": "boolean", "description": "do not shorten long results" },
            }), &[], json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false })),
            tool("genga_scene", "What is in the scene", "What is in the scene: objects with place, size and material, camera, frames, render settings, and hints about likely mistakes. Start here.", json!({
                "objects": { "type": ["string", "array"], "items": { "type": "string" }, "description": "only these: a name, a list or a pattern like \"Tree*\"" },
                "detail": { "type": "boolean", "description": "with modifiers, constraints, animation, vertex counts; for up to 5 named objects everything" },
                "limit": { "type": "integer", "minimum": 1, "description": "at most this many lines (default 60)" },
                "use": { "type": "string", "enum": ["window", "own"], "description": "which document to work on: \"window\" is the one the user has open, \"own\" is a separate one that leaves the window alone" },
            }), &[], reads.clone()),
            tool("genga_look", "Look at the scene", "A quick picture to judge the work by eye, usually well under a second. Also tells what is hidden or outside the picture. Use \"sheet\" to check a layout, the camera view to check the composition and light, `objects` for a close-up, `frames` to check motion.", json!({
                "view": { "type": ["string", "array"], "items": { "type": "number" }, "description": "\"camera\" (default), \"sheet\" (four views with names and a metre grid), \"turntable\" (eight sides), \"front\", \"back\", \"left\", \"right\", \"top\", \"bottom\", \"three_quarter\", \"three_quarter_left\", \"three_quarter_back\", \"above\", a camera's name, or the direction [x, y, z] to look from" },
                "objects": { "type": ["string", "array"], "items": { "type": "string" }, "description": "fill the picture with these: name, list or pattern" },
                "alone": { "type": "boolean", "description": "show only `objects`, nothing in front of them" },
                "hide": { "type": ["string", "array"], "items": { "type": "string" }, "description": "leave these out of this picture: \"Ceiling\", \"Wall*\"" },
                "frame": { "type": "number", "description": "look at this frame" },
                "frames": { "type": ["integer", "array"], "items": { "type": "number" }, "description": "motion as a strip: how many frames (2 to 16, over the whole range) or a list like [1, 12, 24]" },
                "size": { "type": ["string", "integer"], "description": "\"small\" (640), \"medium\" (1024, default), \"large\" (1456), or pixels" },
                "engine": { "type": "string", "enum": ["render", "solid"], "description": "\"render\": real light and materials (default for the camera and close-ups); \"solid\": colours and textures in neutral light (default for the others)" },
                "labels": { "type": "boolean", "description": "write object names into the picture (default only on the sheet)" },
                "wire": { "type": "boolean", "description": "show polygon edges" },
                "grid": { "type": "boolean", "description": "metre grid (default in all views but the camera's)" },
            }), &[], reads.clone()),
            tool("genga_render", "Render a picture", "Render the final picture from the scene's camera in full quality and save it. The answer has a small copy. For quick checks use genga_look. Settings given here count for this picture only; render.settings changes the scene.", json!({
                "path": { "type": "string", "description": "\"out.png\" (.jpg, .exr); without it a file in Genga's cache folder" },
                "width": { "type": "integer", "minimum": 1, "maximum": 16384 },
                "height": { "type": "integer", "minimum": 1, "maximum": 16384 },
                "samples": { "type": "integer", "minimum": 1, "description": "more = less noise; 64 draft, 128 to 512 good" },
                "engine": { "type": "string", "description": "PATH (realistic), FAST, TOON (anime), SOLID; default: the scene's" },
                "camera": { "type": "string" },
                "frame": { "type": "number" },
                "transparent": { "type": "boolean", "description": "no background (PNG)" },
                "upscale": { "type": "boolean", "description": "true: PATH is 10 to 20 times faster with an NVIDIA RTX card, a little softer (default false)" },
                "pass": { "type": "string", "description": "\"depth\", \"normal\", \"albedo\" or \"objects\" instead of the picture" },
            }), &[], writes_files.clone()),
            tool("genga_film", "Render a film", "Render the animation to a video file with sound (.mp4, .webm, .gif, or a picture sequence \"shot_####.png\"). Runs in the background: returns when it is finished, or after a while with a job number for genga_job. Check the motion with genga_look {\"frames\": 8} first.", json!({
                "path": { "type": "string", "description": "\"film.mp4\"" },
                "frame_start": { "type": "integer" },
                "frame_end": { "type": "integer" },
                "width": { "type": "integer", "minimum": 1, "maximum": 16384 },
                "height": { "type": "integer", "minimum": 1, "maximum": 16384 },
                "samples": { "type": "integer", "minimum": 1 },
                "engine": { "type": "string", "description": "PATH, FAST, TOON; default: the scene's" },
                "sound": { "type": "boolean", "description": "with the sound strips (default true)" },
                "upscale": { "type": "boolean", "description": "false traces every pixel: PATH is 10 to 20 times slower, fine patterns a little sharper (default true)" },
            }), &["path"], writes_files),
            tool("genga_job", "Wait for or stop a render", "Wait for a film or render that runs in the background, see how far it is, or stop it. Without parameters: all jobs.", json!({
                "id": { "type": "integer", "minimum": 1 },
                "cancel": { "type": "boolean" },
                "wait": { "type": "number", "minimum": 0, "description": "seconds to wait for the end (default 45, at most 600)" },
            }), &[], json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true })),
            tool("genga_python", "Run Python", "Run a Python script on the open document, as one undo step. It has Blender's `bpy` (angles in radians there) and `genga` (genga.ops.object.add(type=\"cube\"), degrees). Best for loops, random variation and shapes from formulas; for the rest genga_run is shorter. Variables live on between calls; print() comes back.", json!({
                "code": { "type": "string" },
                "file": { "type": "string", "description": "run this script file instead" },
                "args": { "type": "array", "items": { "type": "string" }, "description": "sys.argv[1:]" },
                "look": look,
            }), &[], json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true })),
        ]
    })
}

fn read<P: DeserializeOwned>(tool: &str, v: Value) -> Result<P> {
    let def = list().iter().find(|t| t["name"] == tool);
    let known: Vec<&str> = def.and_then(|d| d["inputSchema"]["properties"].as_object()).into_iter().flatten().map(|(k, _)| &**k).collect();
    let mut v = if v.is_null() { json!({}) } else { v };
    let Some(o) = v.as_object_mut() else { return Err(Error::invalid(format!("{tool} takes an object like {{\"{}\": ...}}", known.first().unwrap_or(&"")))) };
    // "device" is for the command line; an agent has no reason to choose
    if let Some(bad) = o.keys().find(|k| !known.contains(&&***k) && !(*k == "device" && matches!(tool, "genga_render" | "genga_film"))) {
        return Err(Error::invalid(format!("{tool}: {}", Error::not_found("parameter", bad, known.iter().copied()))));
    }
    // text where a number, list or object is meant
    for (k, x) in o.iter_mut() {
        let s = &def.unwrap()["inputSchema"]["properties"][k];
        if let Some(t) = x.as_str().filter(|t| !s["type"].is_null() && !genga_ops::fits(s, &json!(t)) || t.trim_start().starts_with(['[', '{'])) {
            if let Ok(y) = serde_json::from_str::<Value>(t) {
                *x = y;
            }
        }
    }
    let wrong = o.iter().find(|(k, x)| !x.is_null() && !genga_ops::fits(&def.unwrap()["inputSchema"]["properties"][*k], x) && *k != "ops" && *k != "view" && *k != "frames" && *k != "size").map(|(k, x)| (k.clone(), x.clone()));
    serde_json::from_value(v).map_err(|e| {
        Error::invalid(match wrong {
            Some((k, x)) => {
                let s = &def.unwrap()["inputSchema"]["properties"][&k];
                format!("{tool}: \"{k}\" must be {}, not {}", genga_ops::expected(s), short(&file::compact(&x), 80))
            }
            None => format!("{tool}: {e}"),
        })
    })
}

/// Run a tool by name. Never takes long, except for what the operators in it do: films and stills are
/// started as [`jobs`].
pub fn call(desk: Desk, name: &str, mut params: Value) -> Result<Answer> {
    let Desk { session: s, python } = desk;
    // who asks: put there by the live link, shown in the undo history
    let client = params.as_object_mut().and_then(|o| o.shift_remove("_client")).and_then(|c| c.as_str().map(String::from)).unwrap_or("Agent".into());
    if let Some(r) = without_desk(name, &params) {
        return r;
    }
    let before = s.revision();
    let r = progress::watch(s, |s| match name {
        "genga_run" => run(s, &client, read(name, params)?),
        "genga_scene" => scene(s, read(name, params)?),
        "genga_look" => {
            let v: look::Look = read(name, params)?;
            look::look(s, &v)
        }
        "genga_render" => render(s, read(name, params)?),
        "genga_film" => film(s, read(name, params)?),
        "genga_python" => script(s, python, &client, read(name, params)?),
        // for the command line and Python: one operator, its whole result as JSON
        "operator" => {
            let op = params["op"].as_str().ok_or_else(|| Error::invalid("operator: \"op\" is missing"))?.to_string();
            let r = s.call(&op, params["params"].take())?;
            Ok(json!({ "result": r.result, "warnings": r.warnings }).to_string().into())
        }
        "status" => Ok(json!({ "objects": s.doc.objects.len(), "changed": s.is_dirty(), "file": s.doc.path }).to_string().into()),
        _ => Err(Error::not_found("tool", name, list().iter().filter_map(|t| t["name"].as_str()))),
    });
    if s.revision() != before {
        autosave::changed(&s.doc);
        // there will be something to look at soon
        gpu::warm();
    }
    r
}

/// Tools that need no document. They can be answered while something else is running.
pub(crate) fn without_desk(name: &str, params: &Value) -> Option<Result<Answer>> {
    match name {
        "genga_help" => Some(read(name, params.clone()).and_then(help)),
        "genga_job" => Some(read(name, params.clone()).and_then(job)),
        "job_state" => Some(jobs::state(params["id"].as_u64().unwrap_or(0)).map(|s| json!(s).to_string().into())),
        _ => None,
    }
}

// ---------------------------------------------------------------- genga_help

#[derive(Deserialize)]
struct Help {
    query: Option<String>,
    operator: Option<Names>,
    topic: Option<String>,
}
fn help(p: Help) -> Result<Answer> {
    if let Some(t) = p.topic {
        return Ok(guide::topic(&t)?.into());
    }
    if let Some(n) = p.operator {
        let mut out = vec![];
        for n in n.list() {
            if let Some(d) = n.trim_end_matches('*').strip_suffix('.').filter(|d| !d.is_empty()) {
                out.extend(registry().iter().filter(|o| o.name.split('.').next() == Some(d)).map(guide::operator));
                continue;
            }
            let (d, note, _) = forgive::operator(n)?;
            out.push(format!("{}{}", note.map(|n| n + ".\n").unwrap_or_default(), guide::operator(d)));
        }
        return Ok(out.join("\n").into());
    }
    let Some(q) = p.query.filter(|q| !q.trim().is_empty()) else { return Ok(guide::overview().into()) };
    if let Ok((d, note, _)) = forgive::operator(q.trim()) {
        return Ok(format!("{}{}", note.map(|n| n + ".\n").unwrap_or_default(), guide::operator(d)).into());
    }
    if guide::GUIDES.iter().any(|g| g.0 == q.trim()) {
        return Ok(guide::topic(q.trim())?.into());
    }
    Ok(guide::search(&q).into())
}

// ---------------------------------------------------------------- genga_run

#[derive(Deserialize)]
struct Run {
    ops: Option<Value>,
    fix: Option<serde_json::Map<String, Value>>,
    look: Option<Value>,
    #[serde(default)]
    full: bool,
}
/// The steps of the last call that failed, for `fix`.
static FAILED: Mutex<Vec<Value>> = Mutex::new(vec![]);

fn run(s: &mut Session, client: &str, p: Run) -> Result<Answer> {
    let mut steps: Vec<Value> = match (p.ops, &p.fix) {
        (Some(Value::Array(a)), _) => {
            // ["object.add", {...}] is one step
            if a.len() == 2 && a[0].is_string() && a[1].is_object() && a[1].get("op").is_none() { vec![Value::Array(a)] } else { a }
        }
        (Some(v), _) => vec![v],
        (None, Some(_)) => {
            let f = FAILED.lock().unwrap().clone();
            if f.is_empty() {
                return Err(Error::invalid("\"fix\" repairs the last failed genga_run, but none has failed; pass all steps in \"ops\""));
            }
            f
        }
        (None, None) => return Err(Error::invalid("pass \"ops\": [{\"op\": \"object.add\", \"type\": \"cube\"}, ...]; genga_help lists the operators")),
    };
    if let Some(fix) = &p.fix {
        let mut gone = vec![];
        for (k, v) in fix {
            let i = k.trim().parse::<usize>().ok().filter(|i| (1..=steps.len()).contains(i)).ok_or_else(|| Error::invalid(format!("fix: \"{k}\" is not the number of a step, 1 to {}", steps.len())))?;
            if v.is_null() { gone.push(i - 1) } else { steps[i - 1] = v.clone() }
        }
        gone.sort();
        gone.into_iter().rev().for_each(|i| drop(steps.remove(i)));
    }
    if steps.is_empty() {
        return Err(Error::invalid("\"ops\" is an empty list"));
    }
    match run_steps(s, client, &steps, p.full) {
        Ok(mut a) => {
            FAILED.lock().unwrap().clear();
            add_look(s, p.look, &mut a);
            Ok(a)
        }
        Err(e) => {
            *FAILED.lock().unwrap() = steps;
            Err(e)
        }
    }
}
fn run_steps(s: &mut Session, client: &str, steps: &[Value], full: bool) -> Result<Answer> {
    let n = steps.len();
    let again = if n > 1 { format!(" Nothing was changed. Correct it with genga_run {{\"fix\": {{\"%\": {{...}}}}}}, the other {} steps are remembered.", n - 1) } else { String::new() };
    let fail = |i: usize, e: String| Error::invalid(format!("{}{e}.{}", if n > 1 { format!("Step {} of {n} failed: ", i + 1) } else { String::new() }, again.replace('%', &(i + 1).to_string())).replace("..", "."));
    let mut notes: Vec<String> = vec![];
    let mut ops: Vec<(String, Value)> = vec![];
    for (i, v) in steps.iter().enumerate() {
        let (name, params) = forgive::step(v).map_err(|e| fail(i, e.to_string()))?;
        let (d, note, extra) = forgive::operator(&name).map_err(|e| fail(i, e.to_string()))?;
        notes.extend(note);
        let mut q = forgive::params(d, params, &mut notes);
        if let (Some((k, v)), Some(o)) = (extra, q.as_object_mut()) {
            o.entry(k).or_insert(json!(v));
        }
        ops.push((d.name.into(), q));
    }
    // history steps cannot be part of a step themselves
    let history = |op: &str| op == "edit.undo" || op == "edit.redo";
    let lead = ops.iter().take_while(|o| history(&o.0)).count();
    if let Some(i) = ops[lead..].iter().position(|o| history(&o.0)) {
        return Err(fail(lead + i, format!("{} can only come first or alone", ops[lead + i].0)));
    }
    let mut replies: Vec<Reply> = vec![];
    for (op, q) in &ops[..lead] {
        replies.push(s.call(op, q.clone()).map_err(|e| fail(replies.len(), e.to_string()))?);
    }
    let rest = &ops[lead..];
    if let [(op, q)] = rest && registry().get(op).is_ok_and(|d| d.read_only) {
        replies.push(s.call(op, q.clone()).map_err(|e| explain(op, e)).map_err(|e| fail(lead, e))?);
    } else if !rest.is_empty() {
        let label = if let [(op, _)] = rest { format!("{client}: {op}") } else { format!("{client}: {} steps", rest.len()) };
        let done = std::cell::Cell::new(0);
        replies.extend(batch(s, &label, rest, &done).map_err(|e| fail(lead + done.get(), explain(&rest[done.get()].0, e)))?);
    }
    let mut out = if n > 1 { format!("Done, {n} steps.\n") } else { String::new() };
    let mut warnings: Vec<String> = vec![];
    for (i, ((op, q), r)) in ops.iter().zip(&replies).enumerate() {
        let number = if n > 1 { format!("{} ", i + 1) } else { String::new() };
        out.push_str(&format!("{number}{op}: {}\n", brief(op, &r.result, full)));
        warnings.extend(r.warnings.iter().map(|w| format!("{number}{op}: {w}")));
        // a new name that the next steps do not know
        if let (Some(want), Some(got)) = (q["name"].as_str(), r.result["objects"][0]["name"].as_str().or(r.result["name"].as_str())) {
            if want != got && (op.ends_with(".add") || op.ends_with(".create")) {
                warnings.push(format!("{number}{op}: the name \"{want}\" was taken, the new one is \"{got}\""));
            }
        }
    }
    notes.dedup();
    if !warnings.is_empty() {
        out.push_str(&format!("Notes:\n{}\n", warnings.iter().map(|w| format!("- {w}")).collect::<Vec<_>>().join("\n")));
    }
    if !notes.is_empty() {
        out.push_str(&format!("For next time: {}.\n", notes.join("; ")));
    }
    let mut a: Answer = out.trim_end().to_string().into();
    a.images = replies.iter().flat_map(|r| pictures(&r.result)).take(MOST_PICTURES).collect();
    Ok(a)
}
/// More pictures than this in one answer are files only.
const MOST_PICTURES: usize = 12;
/// Files that an operator wants to be looked at: `"pictures": [paths]` in its result.
fn pictures(v: &Value) -> Vec<Vec<u8>> {
    let one = |f: &Value| Some(crate::canvas::encode(&image::ImageReader::open(f.as_str()?).ok()?.with_guessed_format().ok()?.decode().ok()?.into_rgb8()));
    v["pictures"].as_array().into_iter().flatten().take(MOST_PICTURES).filter_map(one).collect()
}
/// Like `Session::batch`, but tells which step failed and keeps the error as it is.
fn batch(s: &mut Session, label: &str, ops: &[(String, Value)], at: &std::cell::Cell<usize>) -> Result<Vec<Reply>> {
    s.batch(label, ops).map_err(|e| {
        // "step 3 of 8 (object.add) failed: ... . Nothing was changed"
        let t = e.to_string();
        let i = t.strip_prefix("step ").and_then(|t| t.split(' ').next()).and_then(|n| n.parse::<usize>().ok()).unwrap_or(1);
        at.set(i - 1);
        let m = t.split_once(") failed: ").map_or(&*t, |x| x.1).trim_end_matches(". Nothing was changed").to_string();
        Error::other(m)
    })
}
/// An error with what the operator takes, when the call itself was wrong.
fn explain(op: &str, e: Error) -> String {
    let t = e.to_string();
    let t = if t.starts_with(op) { t } else { format!("{op}: {t}") };
    if t.contains("missing field") || t.contains("parameter \"") || t.contains(" must be ") {
        if let Ok(d) = registry().get(op) {
            let p: Vec<String> = d.params().iter().map(|(n, _, need)| if *need { format!("{n} (required)") } else { n.to_string() }).collect();
            let known = if t.contains("Available:") { String::new() } else { format!(". It takes: {}", p.join(", ")) };
            let example = guide::example(op).map_or(String::new(), |e| format!(". Example: {}", file::compact(e)));
            return format!("{t}{known}{example}");
        }
    }
    t
}
fn add_look(s: &mut Session, v: Option<Value>, a: &mut Answer) {
    let v = match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => return,
        Some(Value::Bool(true)) => json!({}),
        Some(v @ Value::Object(_)) => v,
        Some(v) => json!({ "view": v }),
    };
    match read::<look::Look>("genga_look", v).and_then(|p| look::look(s, &p)) {
        Ok(l) => {
            a.text.push_str(&format!("\n{}", l.text));
            a.images.extend(l.images);
        }
        // the changes stay
        Err(e) => a.text.push_str(&format!("\nThe changes are made, but there is no picture: {e}")),
    }
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.into() } else { format!("{}...", s.chars().take(max.saturating_sub(3)).collect::<String>()) }
}
/// "[0, 1.5, 2]"
fn nums(v: &Value) -> String {
    match v {
        Value::Array(a) => format!("[{}]", a.iter().map(file::compact).collect::<Vec<_>>().join(", ")),
        v => file::compact(v),
    }
}
fn size(v: &Value) -> String {
    v.as_array().map_or(String::new(), |a| a.iter().map(file::compact).collect::<Vec<_>>().join(" x "))
}
/// The result of an operator, as short as it can be without losing what the next step needs.
fn brief(op: &str, v: &Value, full: bool) -> String {
    if full {
        return short(&file::compact(v), 60_000);
    }
    let mut v = v.clone();
    if let Some(o) = v.as_object_mut() {
        if let Some(Value::Array(list)) = o.get("objects").cloned().filter(|l| l.as_array().is_some_and(|l| !l.is_empty() && l.iter().all(|x| x["name"].is_string() && x["location"].is_array()))) {
            o.shift_remove("objects");
            let more = o.shift_remove("and_more").and_then(|m| m.as_u64()).unwrap_or(0) as usize;
            let one = |x: &Value| {
                let mut t = format!("{} at {}", x["name"].as_str().unwrap_or(""), nums(&x["location"]));
                if x["rotation"].is_array() {
                    t.push_str(&format!(" turned {}", nums(&x["rotation"])));
                }
                if x["size"].is_array() {
                    t.push_str(&format!(" size {}", size(&x["size"])));
                }
                t
            };
            let all = list.len() + more;
            let mut t = if all <= 4 { list.iter().map(one).collect::<Vec<_>>().join("; ") } else { format!("{all} objects: {}, {}, ... {}", one(&list[0]), list[1]["name"].as_str().unwrap_or(""), if more == 0 { one(&list[all - 1]) } else { format!("and {} more", all - 2) }) };
            if !o.is_empty() {
                t.push_str(&format!("; {}", file::compact(&Value::Object(o.clone()))));
            }
            return t;
        }
        if o.is_empty() {
            return "done".into();
        }
    }
    let read_only = registry().get(op).is_ok_and(|d| d.read_only);
    // a story is what the agent writes and reads
    let story = ["story.", "manga.", "voice."].iter().any(|p| op.starts_with(p)) || op.ends_with(".like");
    let (items, chars) = if story { (200, 12_000) } else if read_only { (40, 6000) } else { (12, 500) };
    let t = file::compact(&trim(&v, items));
    if t.chars().count() > chars { format!("{} (shortened; \"full\": true gives everything)", short(&t, chars)) } else { t }
}
fn trim(v: &Value, items: usize) -> Value {
    match v {
        Value::Array(a) if a.len() > items => a.iter().take(items).map(|x| trim(x, items)).chain([json!(format!("... {} more", a.len() - items))]).collect(),
        Value::Array(a) => a.iter().map(|x| trim(x, items)).collect(),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), trim(x, items))).collect()),
        Value::String(s) if s.len() > 400 => json!(short(s, 400)),
        v => v.clone(),
    }
}

// ---------------------------------------------------------------- genga_scene

#[derive(Deserialize)]
struct SceneP {
    objects: Option<Names>,
    #[serde(default)]
    detail: bool,
    limit: Option<usize>,
    /// handled by the MCP server
    #[serde(rename = "use")]
    _use: Option<String>,
}
fn scene(s: &mut Session, p: SceneP) -> Result<Answer> {
    let limit = p.limit.unwrap_or(60).clamp(1, 2000);
    let picked = p.objects.as_ref().map(|n| s.targets(Some(n))).transpose()?;
    if let Some(names) = picked.as_ref().filter(|n| p.detail && n.len() <= 5) {
        let v = s.call("object.info", json!({ "objects": names }))?.result;
        return Ok(short(&file::compact(&trim(&v, 40)), 8000).into());
    }
    let v = s.call("scene.info", json!({ "objects": picked, "detail": p.detail, "limit": 5000 }))?.result;
    let mut out = String::new();
    let doc = &s.doc;
    if picked.is_none() {
        let f = &v["frames"];
        let file = match &doc.path {
            Some(p) => format!("{}{}", paths::short(p), if s.is_dirty() { " (changes not saved)" } else { "" }),
            None => "not saved yet".into(),
        };
        let r = &v["render"];
        out.push_str(&format!("{} objects; file: {file}; frame {} of {}-{} at {} fps ({} s); camera: {}; {} {} samples {}, {}\n", doc.objects.len(), f["current"].as_f64().unwrap_or(1.0), f["start"], f["end"], f["fps"].as_f64().unwrap_or(24.0), (f["seconds"].as_f64().unwrap_or(0.0) * 10.0).round() / 10.0, v["camera"].as_str().unwrap_or("none"), size(&r["size"]), r["engine"].as_str().unwrap_or(""), r["samples"], r["view_transform"].as_str().unwrap_or("")));
        if let Some(b) = v.get("bounds") {
            out.push_str(&format!("Everything lies within {} to {}\n", nums(&b["min"]), nums(&b["max"])));
        }
    }
    let list = v["objects"].as_array().cloned().unwrap_or_default();
    let lines = object_lines(&list, picked.is_some() && list.len() <= limit);
    out.push_str(&lines.iter().take(limit).cloned().collect::<Vec<_>>().join("\n"));
    if lines.len() > limit {
        out.push_str(&format!("\n... {} more lines; use \"objects\" with a pattern or \"limit\"", lines.len() - limit));
    }
    if picked.is_none() {
        for (k, x) in v.as_object().into_iter().flatten() {
            if ["file", "objects", "frames", "camera", "render", "bounds", "hints", "more_objects"].contains(&&**k) || x.as_array().is_some_and(|a| a.is_empty()) || (k == "mode" && x == "OBJECT") {
                continue;
            }
            out.push_str(&format!("\n{k}: {}", short(&file::compact(&trim(x, 12)), 600)));
        }
        for h in v["hints"].as_array().into_iter().flatten() {
            out.push_str(&format!("\nHint: {}", h.as_str().unwrap_or("")));
        }
    }
    Ok(out.trim().to_string().into())
}
/// One line per object; many equal ones ("Post.001", "Post.002"...) share one.
fn object_lines(list: &[Value], every: bool) -> Vec<String> {
    let base = |n: &str| match n.rsplit_once('.') {
        Some((a, b)) if b.len() >= 3 && b.bytes().all(|c| c.is_ascii_digit()) => a.to_string(),
        _ => n.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches([' ', '_', '-']).to_string(),
    };
    // everything but name and place
    let looks = |v: &Value| {
        let mut o = v.as_object().cloned().unwrap_or_default();
        for k in ["name", "location", "rotation"] {
            o.shift_remove(k);
        }
        let mut t = String::new();
        if let Some(ty) = o.shift_remove("type") {
            t.push_str(&format!(" {}", ty.as_str().unwrap_or("")));
        }
        if let Some(s) = o.shift_remove("size") {
            t.push_str(&format!(" size {}", size(&s)));
        }
        for (k, x) in o {
            let x = match &x {
                Value::String(s) => s.clone(),
                Value::Array(a) if a.iter().all(|v| v.is_string()) => a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "),
                x => short(&file::compact(x), 160),
            };
            t.push_str(&format!("; {}: {x}", k.replace('_', " ")));
        }
        t
    };
    let mut groups: IndexMap<(String, String), Vec<&Value>> = IndexMap::new();
    for v in list {
        let n = v["name"].as_str().unwrap_or("");
        let key = if every { n.to_string() } else { base(n) };
        groups.entry((key, looks(v))).or_default().push(v);
    }
    let mut out = vec![];
    for ((_, looks), g) in groups {
        let turned = |v: &Value| if v["rotation"].is_array() { format!(" turned {}", nums(&v["rotation"])) } else { String::new() };
        if g.len() < 4 {
            out.extend(g.iter().map(|v| format!("{}:{looks} at {}{}", v["name"].as_str().unwrap_or(""), nums(&v["location"]), turned(v))));
            continue;
        }
        let name = |v: &Value| v["name"].as_str().unwrap_or("").to_string();
        let places = if g.len() <= 8 {
            format!("at {}", g.iter().map(|v| nums(&v["location"])).collect::<Vec<_>>().join(" "))
        } else {
            let at: Vec<Vec3> = g.iter().filter_map(|v| serde_json::from_value(v["location"].clone()).ok()).collect();
            let b = Aabb::from_points(&at);
            format!("between {} and {}", nums(&json!(b.min)), nums(&json!(b.max)))
        };
        out.push(format!("{} times {}, {} ... {}:{looks} {places}", g.len(), name(g[0]), name(g[1]), name(g[g.len() - 1])));
    }
    out
}

// ---------------------------------------------------------------- genga_render, genga_film, genga_job

fn known(op: &str) -> Result<()> {
    registry().get(op).map(|_| ()).map_err(|_| Error::unsupported(format!("{op} is not part of this version of Genga")))
}
/// Only what the operator of this version knows; the rest becomes a remark.
fn for_op(op: &str, v: Value, missing: &mut Vec<String>) -> Value {
    let Ok(d) = registry().get(op) else { return v };
    let Value::Object(o) = v else { return v };
    let (a, b): (serde_json::Map<_, _>, serde_json::Map<_, _>) = o.into_iter().filter(|(_, v)| !v.is_null()).partition(|(k, _)| d.schema["properties"].get(k).is_some());
    missing.extend(b.into_iter().map(|x| x.0));
    Value::Object(a)
}
/// Settings for one picture or film: they go into the job's copy of the scene.
#[derive(Default)]
struct Settings {
    engine: Option<Engine>,
    samples: Option<u32>,
    device: Option<Device>,
}
impl Settings {
    /// Also adds the missing side of the picture, in the proportions of the scene.
    fn take(s: &Session, p: &mut serde_json::Map<String, Value>) -> Result<Settings> {
        fn word<T: DeserializeOwned>(v: &Value, what: &'static str, all: &[&str]) -> Result<Option<T>> {
            if v.is_null() {
                return Ok(None);
            }
            let w = v.as_str().unwrap_or("").to_uppercase();
            serde_json::from_value(json!(w)).map(Some).map_err(|_| Error::not_found(what, &w, all.iter().copied()))
        }
        let get = |k: &str| p.get(k).unwrap_or(&Value::Null);
        let q = Settings {
            engine: word(get("engine"), "engine", &["PATH", "FAST", "TOON", "SOLID"])?,
            samples: get("samples").as_u64().map(|v| v.clamp(1, 1 << 20) as u32),
            device: word(get("device"), "device", &["AUTO", "GPU", "OPTIX", "CUDA", "CPU"])?,
        };
        p.remove("device");
        if let Some(e) = q.engine {
            p.insert("engine".into(), json!(e));
        }
        let (w, h) = s.doc.scene.render.size();
        let side = |v: f64| json!(v.round().clamp(1.0, 16384.0) as u32);
        match (get_f(p, "width"), get_f(p, "height")) {
            (Some(x), None) => drop(p.insert("height".into(), side(x * h as f64 / w as f64))),
            (None, Some(y)) => drop(p.insert("width".into(), side(y * w as f64 / h as f64))),
            _ => {}
        }
        Ok(q)
    }
    fn apply(&self, s: &mut Session, missing: &mut Vec<String>) {
        let r = &mut s.doc.scene_mut().render;
        r.engine = self.engine.unwrap_or(r.engine);
        r.samples = self.samples.unwrap_or(r.samples);
        r.device = self.device.unwrap_or(r.device);
        missing.retain(|m| m != "engine" && m != "samples");
    }
}
fn get_f(p: &serde_json::Map<String, Value>, k: &str) -> Option<f64> {
    p.get(k).and_then(|v| v.as_f64())
}
fn render(s: &mut Session, mut p: serde_json::Map<String, Value>) -> Result<Answer> {
    known("render.image")?;
    let own = Settings::take(s, &mut p)?;
    let camera = p.get("camera").and_then(|c| c.as_str()).map(String::from);
    match &camera {
        Some(c) if !matches!(s.doc.object(c)?.data, ObjectData::Camera(_)) => return Err(Error::invalid(format!("\"{c}\" is not a camera"))),
        None if s.eval().camera.is_none() => return Err(Error::invalid("the scene has no camera: camera.frame makes one and points it at the objects")),
        _ => {}
    }
    let path = match p.get("path").and_then(|v| v.as_str()) {
        Some(q) => {
            let q = Path::new(q);
            match q.extension().map(|e| e.to_string_lossy().to_lowercase()) {
                None => q.with_extension("png"),
                Some(e) if ["png", "jpg", "jpeg", "exr", "webp", "tga", "bmp", "hdr"].contains(&&*e) => q.to_path_buf(),
                Some(e) if ["mp4", "webm", "gif", "mov"].contains(&&*e) => return Err(Error::invalid("that is a film; use genga_film")),
                Some(e) => return Err(Error::invalid(format!("cannot write .{e} pictures; use .png, .jpg, .webp or .exr"))),
            }
        }
        None => paths::free(&paths::cache().join("renders"), "render", "png"),
    };
    let path = std::path::absolute(&path).unwrap_or(path);
    if let Some(d) = path.parent() {
        paths::make(d)?;
    }
    p.insert("path".into(), json!(path));
    let mut missing = vec![];
    let q = for_op("render.image", Value::Object(p), &mut missing);
    let id = jobs::start(s, format!("picture {}", paths::short(&path)), move |s| {
        own.apply(s, &mut missing);
        let shared = if own.device.is_some() { s.take_renderer() } else { None };
        let r = s.call("render.image", q);
        if let Some(r) = shared {
            s.give_renderer(r);
        }
        let r = r?;
        let mut text = format!("Saved {} {}.", path.display(), file::compact(&trim(&without(&r.result, "path"), 12)));
        r.warnings.iter().for_each(|w| text.push_str(&format!(" Note: {w}.")));
        if !missing.is_empty() {
            text.push_str(&format!(" This version does not know: {}.", missing.join(", ")));
        }
        let images = image::open(&path).ok().map(|i| crate::canvas::encode(&small(&i))).into_iter().collect();
        Ok(Answer { text, images })
    })?;
    Ok(format!("Job {id} started: rendering the picture. genga_job {{\"id\": {id}}} waits for it.").into())
}
fn without(v: &Value, key: &str) -> Value {
    let mut v = v.clone();
    v.as_object_mut().map(|o| o.shift_remove(key));
    v
}
/// At most 1024 pixels on the longer side.
fn small(i: &image::DynamicImage) -> image::RgbImage {
    let f = 1024.0 / i.width().max(i.height()) as f32;
    let rgb = if i.color().has_alpha() { crate::canvas::flatten(&i.to_rgba8()) } else { i.to_rgb8() };
    if f < 1.0 { crate::canvas::shrink(&rgb, f) } else { rgb }
}
fn film(s: &mut Session, mut p: serde_json::Map<String, Value>) -> Result<Answer> {
    let path = p.get("path").and_then(|v| v.as_str()).map(String::from).ok_or_else(|| Error::invalid("genga_film: pass \"path\", for example \"film.mp4\""))?;
    known("film.render")?;
    let own = Settings::take(s, &mut p)?;
    let path = std::path::absolute(&path).unwrap_or(path.into());
    if let Some(d) = path.parent() {
        paths::make(d)?;
    }
    let sc = &s.doc.scene;
    let get = |k: &str, d: i32| p.get(k).and_then(|v| v.as_i64()).map_or(d, |v| v as i32);
    let (a, b, fps) = (get("frame_start", sc.frame_start), get("frame_end", sc.frame_end), sc.fps);
    if b < a {
        return Err(Error::invalid(format!("frame_end {b} is before frame_start {a}")));
    }
    if s.eval().camera.is_none() {
        return Err(Error::invalid("the scene has no camera: camera.frame makes one and points it at the objects"));
    }
    let mut q = p.clone();
    q.insert("path".into(), json!(path));
    let mut missing = vec![];
    let q = for_op("film.render", Value::Object(q), &mut missing);
    let what = format!("film {}, frames {a}-{b}", paths::short(&path));
    let id = jobs::start(s, what, move |s| {
        own.apply(s, &mut missing);
        let r = s.call("film.render", q)?;
        let mut text = format!("Saved {} ({:.1} s) {}.", path.display(), (b - a + 1) as f32 / fps, file::compact(&trim(&without(&r.result, "path"), 12)));
        r.warnings.iter().for_each(|w| text.push_str(&format!(" Note: {w}.")));
        if !missing.is_empty() {
            text.push_str(&format!(" This version does not know: {}.", missing.join(", ")));
        }
        text.push_str(" The picture shows frames of it.");
        Ok(Answer { text, images: look::contact_sheet(s, a, b).ok().into_iter().collect() })
    })?;
    Ok(format!("Job {id} started: rendering {} frames. genga_job {{\"id\": {id}}} waits for it.", b - a + 1).into())
}
#[derive(Deserialize)]
struct JobP {
    id: Option<u64>,
    #[serde(default)]
    cancel: bool,
    /// waiting is done by whoever carries the answer, not here
    #[serde(rename = "wait")]
    _wait: Option<f32>,
}
fn job(p: JobP) -> Result<Answer> {
    let Some(id) = p.id else { return Ok(jobs::list().into()) };
    if p.cancel {
        jobs::cancel(id)?;
        return Ok(format!("Job {id} is being stopped.").into());
    }
    jobs::answer(id)
}

// ---------------------------------------------------------------- genga_python

#[derive(Deserialize)]
struct Script {
    code: Option<String>,
    file: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    look: Option<Value>,
}
fn script(s: &mut Session, python: &mut genga_py::Python, client: &str, p: Script) -> Result<Answer> {
    let code = match (&p.code, &p.file) {
        (Some(c), None) => c.clone(),
        (None, Some(f)) => std::fs::read_to_string(f).map_err(|e| Error::io(f, e))?,
        _ => return Err(Error::invalid("genga_python takes \"code\" or \"file\"")),
    };
    let before = (s.doc.objects.len(), s.revision());
    let o = python.run(s, &code, p.file.as_deref(), &p.args);
    let clip = |t: &str| if t.chars().count() > 8000 { let n = t.chars().count(); format!("{}\n... {} characters left out ...\n{}", t.chars().take(5000).collect::<String>(), n - 7500, t.chars().skip(n - 2500).collect::<String>()) } else { t.trim_end().to_string() };
    if let Some(e) = o.error {
        let out = if o.stdout.trim().is_empty() { String::new() } else { format!("\nPrinted before that:\n{}", clip(&o.stdout)) };
        return Err(Error::other(format!("the script failed, nothing was changed:\n{}{out}", clip(&e))));
    }
    let mut text = clip(&o.stdout);
    if let Some(v) = o.value.filter(|v| v != "None") {
        text.push_str(&format!("{}= {}", if text.is_empty() { "" } else { "\n" }, clip(&v)));
    }
    if s.revision() != before.1 {
        text.push_str(&format!("{}The document has changed ({client}); it has {} objects (before: {}).", if text.is_empty() { "" } else { "\n" }, s.doc.objects.len(), before.0));
    } else if text.is_empty() {
        text = "The script ran and printed nothing; the document is unchanged.".into();
    }
    let mut a = Answer::from(text);
    add_look(s, p.look, &mut a);
    Ok(a)
}
