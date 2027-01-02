//! The finished and half finished assets of a folder: what is there, how far one is, and back into the scene.

use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

/// While a step runs, and after one has failed.
#[derive(Serialize, Deserialize)]
struct Now {
    step: Step,
    /// seconds since 1970
    since: u64,
    process: u32,
    #[serde(default)]
    failed: Option<String>,
}
pub(super) fn clock() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
/// Tell others, also other programs, which step runs here now.
pub(super) fn begin(f: &Folder, step: Step) {
    note(f, &Now { step, since: clock(), process: std::process::id(), failed: None });
}
pub(super) fn fail(f: &Folder, step: Step, why: &str) {
    note(f, &Now { step, since: clock(), process: 0, failed: Some(why.into()) });
}
fn note(f: &Folder, n: &Now) {
    _ = std::fs::write(f.file("now.json"), json!(n).to_string());
}
pub(super) fn end(f: &Folder) {
    _ = std::fs::remove_file(f.file("now.json"));
}

/// Keep the call beside the steps, so that it can be repeated by the folder alone.
pub(super) fn remember(s: &Session, f: &Folder, p: &Create, name: &str, kind: Kind) {
    let mut p = p.clone();
    (p.name, p.kind) = (Some(name.into()), Some(kind));
    p.picture = p.picture.map(|x| s.doc.resolve_path(&x).to_string_lossy().into_owned());
    (p.path, p.until, p.location, p.redo) = (None, None, None, vec![]);
    _ = std::fs::write(f.file("call.json"), serde_json::to_string_pretty(&p).unwrap_or_default());
}
/// A call with nothing but a folder goes on with what was asked for there; what it says anew counts. New words
/// alone describe the picture of the folder, when it was made from one.
pub(super) fn go_on(s: &Session, p: Create) -> Result<Create> {
    let (None, Some(dir)) = (&p.picture, &p.path) else { return Ok(p) };
    let steps = s.doc.resolve_path(dir).join("steps");
    let kept = std::fs::read_to_string(steps.join("call.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let Some(mut old) = kept.or_else(|| call_of(&s.doc.resolve_path(dir))) else { return Ok(p) };
    if p.words.is_some() && !old["picture"].is_string() { return Ok(p) }
    // whoever asks for the moves, or for all of it, wants some
    if p.until.is_some_and(|u| u >= Step::Moves) && old["moves"].as_array().is_some_and(|m| m.is_empty()) {
        old["moves"] = Value::Null;
    }
    let usual = [("quality", json!(made::QualityP::default())), ("style", json!(Style::default())), ("engine", json!(Engine::default()))];
    for (k, v) in json!(p).as_object().into_iter().flatten() {
        if !v.is_null() && !usual.contains(&(k, v.clone())) {
            old[k] = v.clone();
        }
    }
    // the picture may be gone, the copy of it is not
    if old["picture"].as_str().is_some_and(|x| !Path::new(x).is_file()) && steps.join("picture.png").is_file() {
        old["picture"] = json!(steps.join("picture.png"));
    }
    serde_json::from_value(old).map_err(|e| Error::io(steps.join("call.json"), e))
}

/// The call that must have made an asset, from what it left behind; for folders without a `call.json`.
fn call_of(dir: &Path) -> Option<Value> {
    let (r, picture) = (told(dir), dir.join("steps/picture.png"));
    if !picture.is_file() || !r["kind"].is_string() {
        return None;
    }
    let mut call = json!({ "picture": picture, "name": r["name"], "kind": r["kind"] });
    let d = document(dir).and_then(|p| genga_core::file::load(p).ok());
    let asset = d.as_ref().and_then(|d| d.doc.objects.values().find_map(|o| o.props.get("asset").cloned())).unwrap_or_default();
    for k in ["faces", "height", "engine"] {
        if !asset[k].is_null() {
            call[k] = asset[k].clone();
        }
    }
    Some(call)
}

/// Where a step leaves its document, and the picture that [`show`] takes of it.
fn made_by(step: Step) -> Option<&'static str> {
    Some(match step {
        Step::Model => RAW,
        Step::Clean => "clean.genga",
        Step::Join => "joined.genga",
        Step::Detail => "detailed.genga",
        Step::Rig => "rigged.genga",
        Step::Moves => "moving.genga",
        _ => return None,
    })
}
/// A small picture of what a step has made, for people who watch and for agents that want to stop early.
/// It is a help: when it fails, the step is good all the same.
pub(super) fn show(s: &mut Session, f: &Folder, step: Step) {
    let Some(file) = made_by(step) else { return };
    let r = aside(s, |s| -> Result<RgbaImage> {
        if file.ends_with(".glb") {
            s.sub("file.import", json!({ "path": f.file(file) }))?;
        } else {
            s.doc = genga_core::file::load(f.file(file))?.doc;
        }
        let all: Vec<String> = s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Mesh(_)) && !o.hide_render).map(|(n, _)| n.clone()).collect();
        let main = object_in(&f.dir).filter(|o| all.contains(o)).or(all.first().cloned()).ok_or_else(|| Error::other("nothing to see"))?;
        let mut d = s.doc.clone();
        d.scene_mut().view.view_transform = ViewTransform::Standard;
        // a moment of the first move that goes somewhere
        if step == Step::Moves {
            let moves = moves_in(&d, &main);
            if let Some(m) = moves.iter().find(|m| m.name != "idle").or(moves.first()) {
                let (new, [from, to]) = playing(&d, &main, &m.name)?;
                d = new;
                d.scene_mut().frame_current = (from + (to - from) * 0.3).round();
            }
        }
        let shown: Vec<String> = parts_with(&d, &main).into_iter().filter(|n| all.contains(n)).collect();
        for n in all.iter().filter(|n| !shown.contains(n)) {
            d.object_mut(n)?.hide_render = true;
        }
        Ok(shot(s, &d, &Shot { width: 400, height: 400, samples: 24, focus: shown, from: vec3(-0.6, -1.0, 0.35) }))
    });
    match r {
        Ok(i) => _ = write(&i, &f.file(&format!("{}.png", step.name()))),
        Err(e) => log::warn!("no picture of the step \"{}\": {e}", step.name()),
    }
}
/// What was not made by asset.create can come back too: its model lies where a step would have left it.
pub(crate) fn keep(s: &mut Session, dir: &Path, mut d: Doc, object: &str) -> Result<()> {
    if dir.join("steps/steps.json").is_file() {
        return Ok(());
    }
    let f = Folder::open(dir.into(), vec![])?;
    d.object_mut(object)?.props.entry("asset").or_insert_with(|| json!({}));
    d.purge();
    genga_core::file::save(&d, f.file("clean.genga"))?;
    show(s, &f, Step::Clean);
    Ok(())
}
fn owner(d: &Doc, object: &str) -> String {
    check::skeleton_of(d, object).unwrap_or_else(|| object.to_string())
}
/// The moves of an asset, by its mesh.
pub fn moves_in(d: &Doc, object: &str) -> Vec<check::Move> {
    if d.objects.contains_key(object) { check::moves_of(d, &owner(d, object)) } else { vec![] }
}
/// A document in which the asset does this move, and the frames from which to which it goes.
pub fn playing(d: &Doc, object: &str, name: &str) -> Result<(Doc, [f32; 2])> {
    let all = moves_in(d, object);
    let m = all.iter().find(|m| m.name == name).ok_or_else(|| Error::not_found("move", name, all.iter().map(|m| &*m.name)))?;
    let owner = owner(d, object);
    let mut names = vec![owner.as_str()];
    names.extend(d.objects.keys().filter(|n| **n != owner).map(|n| &**n));
    Ok((check::playing(d, &names, m)?, m.frames))
}
/// The model with everything that hangs on it: skeleton, wheels, lid, the thing in its hand.
pub fn parts_with(d: &Doc, object: &str) -> Vec<String> {
    let top = check::skeleton_of(d, object).unwrap_or_else(|| object.to_string());
    let mut all = vec![top];
    let mut k = 0;
    while k < all.len() {
        let new: Vec<String> = d.objects.iter().filter(|(n, o)| o.parent.as_deref() == Some(&*all[k]) && !all.contains(*n)).map(|(n, _)| n.clone()).collect();
        all.extend(new);
        k += 1;
    }
    // before there is a hand to hold it, the weapon stands beside the figure
    let beside = d.objects.get(object).and_then(|o| o.props.get("asset")?["held"].as_str()).filter(|h| d.objects.contains_key(*h));
    for n in [Some(object), beside].into_iter().flatten() {
        if !all.iter().any(|a| a == n) {
            all.push(n.to_string());
        }
    }
    all
}

fn told(dir: &Path) -> Value {
    std::fs::read_to_string(dir.join("report.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}
fn done(dir: &Path) -> BTreeMap<Step, Done> {
    std::fs::read_to_string(dir.join("steps/steps.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}
/// What the mesh is called in the documents of the steps.
fn object_in(dir: &Path) -> Option<String> {
    let d = done(dir);
    d.get(&Step::Clean)?.result["object"].as_str().map(String::from)
}
fn is_asset(dir: &Path) -> bool {
    dir.join("steps").is_dir() || dir.join("report.json").is_file()
}
/// The newest document of an asset. One that is older than the step before it belongs to an earlier try.
fn document(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(PathBuf, SystemTime)> = None;
    for step in [Step::Clean, Step::Join, Step::Detail, Step::Rig, Step::Moves] {
        let p = dir.join("steps").join(made_by(step)?);
        let Some(t) = std::fs::metadata(&p).and_then(|m| m.modified()).ok() else { continue };
        if best.as_ref().is_none_or(|b| b.1 <= t) {
            best = Some((p, t));
        }
    }
    best.map(|b| b.0)
}

/// Finished and half finished assets of a folder, newest first, with a picture of each. Give the folder of one asset
/// to see how far it is: every step with its seconds and pictures, the one that runs now, and what failed.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct List {
    /// folder that holds the folders of assets, or the folder of one
    path: String,
}
pub(super) fn list(s: &mut Session, p: List) -> Result<Value> {
    let dir = s.doc.resolve_path(&p.path);
    if !dir.is_dir() {
        return Err(Error::io(&dir, "this folder does not exist; asset.create makes it"));
    }
    if is_asset(&dir) {
        return Ok(json!({ "folder": dir, "assets": [one(&dir, true)] }));
    }
    let all = std::fs::read_dir(&dir).map_err(|e| Error::io(&dir, e))?;
    let mut all: Vec<Value> = all.flatten().map(|e| e.path()).filter(|p| p.is_dir() && is_asset(p)).map(|p| one(&p, false)).collect();
    all.sort_by_key(|a| std::cmp::Reverse(a["changed"].as_u64()));
    Ok(json!({ "folder": dir, "assets": all }))
}
fn one(dir: &Path, whole: bool) -> Value {
    let (r, d) = (told(dir), done(dir));
    let steps = dir.join("steps");
    let there = |names: &[&str]| names.iter().map(|n| steps.join(n)).find(|p| p.is_file());
    let files = [steps.join("steps.json"), steps.join("now.json"), dir.join("report.json")];
    let changed = files.iter().filter_map(|p| std::fs::metadata(p).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()).max().map_or(0, |d| d.as_secs());
    let call: Value = std::fs::read_to_string(steps.join("call.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let clean = d.get(&Step::Clean).map(|c| c.result.clone()).unwrap_or_default();
    let or = |k: &str| if r[k].is_null() { clean[k].clone() } else { r[k].clone() };
    let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let now: Option<Now> = std::fs::read_to_string(steps.join("now.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
    // a program that was closed or killed does not say so
    let (runs, failed) = match now {
        Some(Now { step, failed: Some(text), .. }) => (None, Some(json!({ "step": step, "text": text }))),
        Some(n) if alive(n.process) => (Some(n), None),
        Some(n) => (None, Some(json!({ "step": n.step, "text": "it was interrupted; asset.create with this path goes on from here" }))),
        None => (None, None),
    };
    let finished = runs.is_none() && failed.is_none() && r.is_object() && document(dir).is_some();
    let mut v = json!({
        "name": r["name"].as_str().or(call["name"].as_str()).unwrap_or(&folder), "path": dir, "finished": finished, "changed": changed,
        "picture": there(&["moves.png", "rig.png", "detail.png", "join.png", "clean.png", "model.png", "subject.png", "front.png", "picture.png"]).or(Some(dir.join("preview.png")).filter(|p| p.is_file())),
    });
    let kind = Some(or("kind")).filter(|k| !k.is_null()).unwrap_or(call["kind"].clone());
    for (k, x) in [("kind", kind), ("triangles", or("triangles")), ("size", or("size"))] {
        if !x.is_null() {
            v[k] = x;
        }
    }
    if let Some(n) = &runs {
        v["now"] = json!({ "step": n.step, "seconds": clock().saturating_sub(n.since) });
    }
    if let Some(f) = failed {
        v["failed"] = f;
    }
    if !whole {
        return v;
    }
    let pictures = |step: Step, d: &Done| -> Vec<PathBuf> {
        let own: Vec<PathBuf> = match step {
            Step::Picture => vec![steps.join("subject.png")],
            Step::Views => {
                // the model is made from these; the rest only marks something
                let main = |n: &&String| !n.contains("_parts") && !n.starts_with("held_");
                let mut l: Vec<&String> = d.files.iter().filter(main).collect();
                l.sort_by_key(|n| ["front.png", "side.png", "quarter.png", "back.png", "held.png"].iter().position(|x| x == n));
                l.into_iter().map(|n| steps.join(n)).collect()
            }
            Step::Export => vec![dir.join("preview.png")],
            _ => vec![steps.join(format!("{}.png", step.name()))],
        };
        own.into_iter().filter(|p| p.is_file()).collect()
    };
    let list = STEPS.iter().map(|step| match d.get(step) {
        // what comes after the running step belongs to an earlier try
        Some(x) if runs.as_ref().is_none_or(|n| *step < n.step) => {
            let mut v = json!({ "step": step, "done": true, "seconds": crate::domains::num(x.seconds), "pictures": pictures(*step, x), "notes": x.notes });
            // made from something that is another one by now
            if x.at > 0 && d.iter().any(|(s, y)| s < step && y.at > x.at) {
                v["out_of_date"] = json!(true);
            }
            v
        }
        // left out on purpose, or because there was no operator for it
        _ if runs.is_none() && d.keys().any(|s| s > step) => json!({ "step": step, "done": false, "skipped": true }),
        _ => json!({ "step": step, "done": false }),
    });
    v["steps"] = list.collect();
    v["document"] = json!(document(dir));
    v["files"] = r["files"].clone();
    v["call"] = call;
    v
}
fn alive(process: u32) -> bool {
    process == std::process::id() || !Path::new("/proc/self").exists() || Path::new(&format!("/proc/{process}")).exists()
}

/// Bring an asset that was made before into the open scene, with its skeleton, parts and moves, ready to look at,
/// correct and export again. The answer is its report.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Open {
    /// the folder of the asset
    path: String,
    /// where it stands; default: the 3D cursor
    location: Option<Xyz>,
}
pub(super) fn open(s: &mut Session, p: Open) -> Result<Value> {
    let dir = s.doc.resolve_path(&p.path);
    let doc = document(&dir).ok_or_else(|| {
        Error::io(&dir, if is_asset(&dir) { "this asset has no model yet; asset.create with this path goes on with it" } else { "this is no folder of asset.create; asset.list shows the assets of a folder, file.import opens a single model" })
    })?;
    let d = genga_core::file::load(&doc)?.doc;
    let object = object_in(&dir).filter(|o| d.objects.contains_key(o)).or_else(|| d.objects.iter().find(|(_, o)| o.props.contains_key("asset")).map(|(n, _)| n.clone()));
    let object = object.ok_or_else(|| Error::io(&doc, "there is no asset in this document"))?;
    let at = p.location.map_or(s.doc.scene.cursor_location, |l| l.0);
    let n = bring(s, d, &object, at, &dir)?;
    let mut r = told(&dir);
    if !r.is_object() {
        r = json!({ "name": object });
    }
    (r["object"], r["path"]) = (json!(n), json!(dir));
    Ok(r)
}
/// Take a finished asset over from its own document. Its moves keep their seconds: a scene in which nothing is
/// animated yet takes over the pictures a second of the asset; in any other the keys move closer together or apart.
pub(super) fn bring(s: &mut Session, mut d: Doc, object: &str, at: Vec3, dir: &Path) -> Result<String> {
    let (own, theirs) = (s.doc.scene.fps, d.scene.fps);
    if !d.actions.is_empty() && own > 0.0 && theirs > 0.0 && (own - theirs).abs() > 1e-3 {
        if s.doc.actions.is_empty() && s.doc.scene.strips.is_empty() && s.doc.scene.markers.is_empty() {
            s.doc.scene_mut().fps = theirs;
            s.note(format!("the scene now has {theirs} pictures a second, as the moves of \"{object}\""));
        } else {
            retime(&mut d, own / theirs);
            s.note(format!("the moves of \"{object}\" were made for {theirs} pictures a second; their keys were moved so that they last as long at {own}"));
        }
    }
    let new = s.doc.append(&d);
    settle(s, &new, object, at, dir)
}
/// Every length in frames times `k`, counted from frame 1. The last key of a loop may then lie between two frames:
/// it still closes there, and nothing is rounded.
fn retime(d: &mut Doc, k: f32) {
    let to = |f: f32| 1.0 + (f - 1.0) * k;
    for a in d.actions.values_mut() {
        for c in &mut Arc::make_mut(a).fcurves {
            for x in &mut c.keyframes {
                x.frame = to(x.frame);
                (x.handle_left[0], x.handle_right[0]) = (to(x.handle_left[0]), to(x.handle_right[0]));
            }
            for m in &mut c.modifiers {
                match m {
                    FModifier::Cycles { .. } => {}
                    // (frame + offset) / scale is the same number for the same moment
                    FModifier::Noise { scale, offset, .. } => (*scale, *offset) = (*scale * k, (*offset + 1.0) * k - 1.0),
                    FModifier::Stepped { frame_step, frame_offset } => (*frame_step, *frame_offset) = (*frame_step * k, to(*frame_offset)),
                }
            }
        }
    }
    for o in d.objects.values_mut() {
        let noted = o.props.get("moves").is_some_and(|m| m.is_object());
        if o.animation.nla_tracks.is_empty() && !noted {
            continue;
        }
        let o = Arc::make_mut(o);
        for s in o.animation.nla_tracks.iter_mut().flat_map(|t| &mut t.strips) {
            for f in [&mut s.frame_start, &mut s.frame_end, &mut s.action_frame_start, &mut s.action_frame_end] {
                *f = to(*f);
            }
            s.blend_in *= k;
            s.blend_out *= k;
        }
        for m in o.props.get_mut("moves").and_then(|m| m.as_object_mut()).into_iter().flat_map(|m| m.values_mut()) {
            if let Some([a, b]) = m.get("frames").and_then(|f| serde_json::from_value::<[f32; 2]>(f.clone()).ok()) {
                m["frames"] = json!([to(a), to(b)]);
            }
        }
    }
}
/// Put what came from a document of a step into place, and remember where it came from.
fn settle(s: &mut Session, new: &IndexMap<String, String>, object: &str, at: Vec3, dir: &Path) -> Result<String> {
    for n in new.values() {
        let o = s.doc.object_mut(n)?;
        if o.parent.is_none() {
            o.location += at;
        }
    }
    let n = new.get(object).cloned().unwrap_or_else(|| object.to_string());
    let o = s.doc.object_mut(&n)?;
    let own = o.props.entry("asset").or_insert_with(|| json!({}));
    if own.is_object() {
        own["folder"] = json!(dir);
        if let Some(h) = own["held"].as_str().and_then(|h| new.get(h)) {
            own["held"] = json!(h);
        }
    }
    s.doc.selection.objects = [n.clone()].into_iter().collect();
    s.doc.selection.active = Some(n.clone());
    Ok(n)
}
