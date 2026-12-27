//! A whole short film from a script: cast, places, acting, speech, cameras, sound.

use super::{act::{Spot, Stage, gaze, lay_body, now, ready, settle, still}, num, shot};
use crate::*;
use genga_anime::{act::{at_ease, pose, seed_of, strike}, motion::*, shot::{Beat, Known, Mistake, Voice, What, read_script, short}, speech};
use genga_core::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Map;

/// Make a whole short film from a script in one call: characters, places, acting, lip-sync, looks, cameras and cuts, subtitles, music. Call it again with a changed script and only the scenes that changed are made again; the others move along in time as they are, nothing doubles. What is left out the second time stays as it was. film.check reads a script without making anything; film.draft shows it fast.
///
/// The script is text, one thing per line, one after the other; `&` in front: together with the line before.
/// ```text
/// SCENE platform
/// Mira at [-0.6, 0] facing Ken
/// Ken at [0.6, 0], sitting on Bench
/// SHOT wide of Mira and Ken, push_in
/// MIRA (worried, to Ken): There you are! [mira1.wav]
/// SHOT close_up of Ken, over Mira
/// KEN: Sorry.
/// & Ken stands up
/// Mira gives Watch to Ken
/// Ken runs off
/// FADE OUT
/// ```
/// Without SHOT lines the cameras are chosen for you. A line that is spoken without a sound file lasts as long as its text needs; name the file later and the lips follow it. Any line can end with {"ref": "page 3 panel 5"} or whatever you want to find again: it comes back in the answers. `SHOT medium of Ken, box 0.1 0.2 0.5 1` puts the subject there in the picture: left, top, right, bottom. The guide "script" lists all lines.
#[derive(Clone, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    /// the lines, as one text or as a list
    #[schemars(with = "Option<String>")]
    script: Option<Value>,
    /// or a file: .txt with the script, .json with all of these parameters
    path: Option<String>,
    /// who plays: name -> what character.create takes, {"file": "ken.vrm"}, or the name of a character that is there. "step": 3 draws one of them alone at every third frame
    cast: Option<Map<String, Value>>,
    /// where: name -> {"build": [operators as {"op": ...}], "marks": {"door": [x, y]}}. Each is built once around [0, 0] and shows only in its scenes
    places: Option<Map<String, Value>>,
    /// operators for the whole film, done once after cast and places: a style, a light
    setup: Option<Vec<Value>>,
    /// default 24
    fps: Option<f32>,
    /// figures get a new drawing only every so many frames and hold it in between, while the camera and the place move in every one: 2 = "on twos", as most anime (default for TOON at 24 frames a second), 3 = calmer, 1 = off, smooth like a game
    figures_every: Option<u32>,
    /// [width, height] of the picture
    size: Option<[u32; 2]>,
    /// how it is drawn; a new film is anime: TOON. PATH is like photographed
    #[schemars(with = "Option<String>", extend("enum" = ["PATH", "FAST", "TOON", "SOLID"]))]
    engine: Option<Engine>,
    /// show what is said; default true
    subtitles: Option<bool>,
    /// 0 .. 1, how loud the music is; default 0.35
    music_volume: Option<f32>,
}
/// Read a film script without changing anything. Takes what film.plan takes and returns the film as data: scenes and shots with start and length, who says what when and with which sound file, the lines that have none yet, the whole length; and every mistake with its line. Without parameters: the film as it is.
#[derive(Clone, Default, Deserialize, JsonSchema)]
struct CheckPlan {
    #[serde(flatten)]
    plan: Plan,
}
/// Kept in the scene: the plan, and what was made from it.
const KEY: &str = "genga_film";
/// A film that was made by other rules is made anew.
const VERSION: u32 = 1;
/// Scenes that stay wait here while others are made.
const ASIDE: f32 = 100_000.0;
/// What acting changes on an object, and what is put back before the film is made again.
const FIELDS: &[&str] = &["location", "rotation_mode", "rotation_euler", "rotation_quaternion", "rotation_axis_angle", "scale", "parent", "parent_bone", "matrix_parent_inverse", "constraints", "animation", "pose", "expressions", "hide_viewport", "hide_render", "props"];

type Json = Map<String, Value>;

/// One scene of the script.
#[derive(Clone, Default)]
struct Script { head: Option<Beat>, beats: Vec<Beat>, place: Option<String>, people: Vec<String> }
/// One scene of the film.
#[derive(Clone, Default)]
struct Part {
    place: Option<String>,
    people: Vec<String>,
    start: f32,
    end: f32,
    rows: Vec<Row>,
    /// what was made for it, in the order of the cuts
    shots: Vec<Cut>,
    music: Vec<(f32, Option<String>, Json)>,
    /// stayed as it was
    kept: bool,
}
/// What a line of the script became: frames counted from the beginning of the scene.
#[derive(Clone, Debug, Deserialize, Serialize)]
struct Row { beat: usize, start: f32, end: f32, what: Json }
#[derive(Clone, Debug, Deserialize, Serialize)]
struct Cut { beat: Option<usize>, start: f32, end: f32, what: Json }
/// Something said, for looks and cameras.
struct Spoken { start: f32, end: f32, who: String, to: Option<String>, strong: bool, scene: usize }
/// Something done with the body.
struct Done { start: f32, end: f32, who: String, op: &'static str, to: Option<String>, scene: usize }
struct Shown { start: f32, scene: usize, params: Json, beat: Option<usize> }
struct Gaze { at: f32, who: String, to: Spot, until: Option<f32> }
#[derive(Default)]
struct Film {
    fps: f32,
    /// frames per drawing of the figures
    every: f32,
    /// name in the script -> armature object
    rigs: IndexMap<String, String>,
    marks: IndexMap<String, Json>,
    /// where relative files are looked for besides the document's own folder
    folder: Option<std::path::PathBuf>,
    subtitles: bool,
    t: f32,
    /// where the beat before began
    before: f32,
    scenes: Vec<Part>,
    said: Vec<Spoken>,
    done: Vec<Done>,
    looks: Vec<Gaze>,
    shots: Vec<Shown>,
    notes: IndexSet<String>,
    wrong: Vec<Mistake>,
    /// a cut has just been made: speech waits a moment
    fresh: bool,
    /// the shot before has to last until here
    hold: f32,
}
impl Film {
    fn mistake(&mut self, b: &Beat, e: Error) {
        self.wrong.push(Mistake { line: b.line, text: b.text.clone(), error: e.to_string() });
    }
}
fn mistakes(w: &[Mistake]) -> Error {
    Error::invalid(format!("{} in the script; nothing was changed\n{}", if w.len() == 1 { "1 mistake".into() } else { format!("{} mistakes", w.len()) }, w.iter().map(|m| m.to_string()).collect::<Vec<_>>().join("\n")))
}

fn plan_op(s: &mut Session, p: Plan) -> Result<Value> {
    let (film, scripts, wrong) = make(s, p, false)?;
    if !wrong.is_empty() { return Err(mistakes(&wrong)) }
    let film = film.unwrap();
    let fps = film.fps;
    s.take_notes();
    for n in unseen(&film, &scripts).iter().chain(&film.notes).take(24) { s.note(n.clone()) }
    let sec = |f: f32| num((f - 1.0) / fps);
    let names = shot::cuts(&s.doc);
    let mut shots = vec![];
    for p in &film.scenes {
        for c in &p.shots {
            let (a, b) = (p.start + c.start, p.start + c.end);
            let part = |k: &str| c.what.get(k).map_or(String::new(), |v| format!(", {k} {v}"));
            shots.push(format!("{} {a}-{b} ({:.1} s) {}{}{}{}", names.iter().find(|n| n.1 == a).map_or("", |n| &n.0), (b - a + 1.0) / fps, words(&c.what), part("hidden"), part("in_frame"), if c.what.get("speaker_face") == Some(&json!(false)) { ", speaker_face false" } else { "" }.to_string() + &part("ref")));
        }
    }
    let scenes: Vec<Value> = film.scenes.iter().zip(&scripts).enumerate().map(|(i, (p, t))| {
        let mut v = json!({ "scene": i + 1, "start": sec(p.start), "seconds": num((p.end - p.start + 1.0) / fps), "frames": [p.start, p.end] });
        if let Some(n) = &p.place { v["place"] = json!(n) }
        if let Some(r) = t.head.as_ref().and_then(|h| h.source.clone()) { v["ref"] = r }
        if p.kept { v["unchanged"] = json!(true) }
        v
    }).collect();
    let end = film.scenes.last().map_or(1.0, |p| p.end);
    let mut out = json!({ "seconds": num(end / fps), "frames": [1, end], "scenes": scenes, "shots": shots });
    let (silent, missing) = without_sound(&film, &scripts);
    if !silent.is_empty() { out["lines_without_sound"] = json!(silent) }
    if !missing.is_empty() { out["missing_files"] = json!(missing) }
    out["next"] = json!("film.draft shows it fast, shot.sheet all shots; film.check gives every line with its time; film.render makes the film");
    Ok(out)
}
/// Lines spoken without a sound file, and files that are named but not there.
fn without_sound(film: &Film, scripts: &[Script]) -> (Vec<usize>, IndexSet<String>) {
    let (mut silent, mut missing) = (vec![], IndexSet::new());
    for (p, t) in film.scenes.iter().zip(scripts) {
        for r in &p.rows {
            if r.what.contains_key("says") && (r.what["sound"].is_null() || r.what.contains_key("missing")) { silent.push(t.beats[r.beat].line) }
            if r.what.contains_key("missing") && let Some(f) = r.what["sound"].as_str() { missing.insert(f.to_string()); }
        }
    }
    (silent, missing)
}
fn check_op(s: &mut Session, p: CheckPlan) -> Result<Value> {
    let before = s.doc.clone();
    let r = make(s, p.plan, true);
    s.doc = before;
    s.take_notes();
    let (film, scripts, wrong) = r?;
    let errors: Vec<Value> = wrong.iter().map(|m| if m.line == 0 { json!({ "in": m.text, "error": m.error }) } else { json!({ "line": m.line, "text": m.text, "error": m.error }) }).collect();
    let mut out = json!({ "ok": wrong.is_empty(), "errors": errors });
    let Some(film) = film else { return Ok(out) };
    for n in unseen(&film, &scripts).iter().chain(&film.notes).take(24) { s.note(n.clone()) }
    let fps = film.fps;
    let sec = |f: f32| num((f - 1.0) / fps);
    let scenes: Vec<Value> = film.scenes.iter().zip(&scripts).enumerate().map(|(i, (p, t))| {
        let times = |v: &mut Json, a: f32, b: f32, beat: Option<usize>| {
            v.insert("start".into(), json!(sec(p.start + a)));
            v.insert("seconds".into(), json!(num((b - a) / fps)));
            if let Some(b) = beat.map(|b| &t.beats[b]) {
                v.insert("line".into(), json!(b.line));
                if let Some(r) = &b.source { v.insert("ref".into(), r.clone()); }
            }
        };
        let lines: Vec<Json> = p.rows.iter().map(|r| { let mut v = r.what.clone(); times(&mut v, r.start, r.end, Some(r.beat)); v }).collect();
        let shots: Vec<Json> = p.shots.iter().map(|c| { let mut v = c.what.clone(); times(&mut v, c.start, c.end + 1.0, c.beat); v.insert("frames".into(), json!([p.start + c.start, p.start + c.end])); if c.beat.is_none() { v.insert("chosen".into(), json!("by film.plan")); } v }).collect();
        let mut v = json!({ "scene": i + 1, "place": p.place, "people": p.people, "start": sec(p.start), "seconds": num((p.end - p.start + 1.0) / fps), "frames": [p.start, p.end], "lines": lines, "shots": shots });
        if let Some(h) = &t.head { v["line"] = json!(h.line); if let Some(r) = &h.source { v["ref"] = r.clone() } }
        if p.kept { v["unchanged"] = json!(true) }
        v
    }).collect();
    let end = film.scenes.last().map_or(1.0, |p| p.end);
    let (silent, missing) = without_sound(&film, &scripts);
    out["seconds"] = json!(num(end / fps));
    out["fps"] = json!(fps);
    out["scenes"] = json!(scenes);
    out["lines_without_sound"] = json!(silent);
    out["missing_files"] = json!(missing);
    Ok(out)
}

/// A fast rough cut with sound and subtitles, for judging time and cameras: small, flat colours, every third picture. For the real thing: film.render.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Draft {
    /// default: draft.mp4 next to the document, or draft_2.mp4 for a scene
    path: Option<String>,
    /// only this scene of film.plan, counted from 1; default: everything
    scene: Option<usize>,
    /// default 480
    width: Option<u32>,
    /// draw every so many frames; default 3
    every: Option<u32>,
    samples: Option<u32>,
    /// default TOON
    engine: Option<String>,
}
fn draft_op(s: &mut Session, p: Draft) -> Result<Value> {
    let film: Json = s.doc.scene.props.get(KEY).and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let mut q = Map::new();
    if let Some(n) = p.scene {
        let all: Vec<Part> = units_of(&film).into_iter().flat_map(|u| u.scenes).collect();
        let Some(x) = n.checked_sub(1).and_then(|i| all.get(i)) else { return Err(Error::invalid(if all.is_empty() { "there is no film with scenes yet: film.plan makes one".into() } else { format!("there is no scene {n}; the film has {}", all.len()) })) };
        q.insert("frame_start".into(), json!(x.start as i32));
        q.insert("frame_end".into(), json!(x.end as i32));
    }
    let (w, h) = s.doc.scene.render.size();
    let even = |x: f32| ((x / 2.0).round() as u32 * 2).max(16);
    let width = p.width.unwrap_or(480).clamp(64, 4096);
    q.insert("width".into(), json!(even(width as f32)));
    q.insert("height".into(), json!(even(width as f32 * h as f32 / w.max(1) as f32)));
    q.insert("frame_step".into(), json!(p.every.unwrap_or(3).clamp(1, 12)));
    q.insert("samples".into(), json!(p.samples.unwrap_or(4)));
    q.insert("engine".into(), json!(p.engine.unwrap_or("TOON".into())));
    q.insert("motion_blur".into(), json!(false));
    q.insert("path".into(), json!(p.path.unwrap_or_else(|| p.scene.map_or("//draft.mp4".into(), |n| format!("//draft_{n}.mp4")))));
    s.sub("film.render", Value::Object(q))
}

/// What the operators remarked, as far as it matters to who writes a script.
fn remarks(s: &mut Session, film: &mut Film, line: Option<usize>) {
    for n in s.take_notes() {
        if n.starts_with("the scene ended") || n.contains("switched the lips off") || n.contains("while speaking") { continue }
        film.notes.insert(line.map_or(n.clone(), |l| format!("line {l}: {n}")));
    }
}

/// Read the script and make the film; for `check` only as far as times need it. Mistakes come back as the third.
fn make(s: &mut Session, p: Plan, check: bool) -> Result<(Option<Film>, Vec<Script>, Vec<Mistake>)> {
    let (p, folder) = complete(s, p)?;
    let names = |m: &Option<Json>| -> Vec<String> { m.iter().flatten().map(|c| c.0.clone()).collect() };
    let (cast_names, place_names) = (names(&p.cast), names(&p.places));
    let text = match &p.script {
        Some(Value::String(t)) => t.clone(),
        Some(Value::Array(v)) => v.iter().map(|l| match l { Value::String(t) => t.replace('\n', " "), v => v.to_string() }).collect::<Vec<_>>().join("\n"),
        Some(_) => return Err(Error::invalid("`script` is a text or a list of lines")),
        None => return Err(Error::invalid("no script yet: pass `script`, one thing per line, or `path`")),
    };
    let (beats, mut wrong) = read_script(&text, &Known { cast: &cast_names, places: &place_names });
    if !wrong.is_empty() && !check { return Ok((None, vec![], wrong)) }
    if beats.is_empty() { return if wrong.is_empty() { Err(Error::invalid("the script is empty")) } else { Ok((None, vec![], wrong)) } }
    let fps = p.fps.unwrap_or(24.0);
    if !(1.0..=240.0).contains(&fps) { return Err(Error::invalid(format!("`fps` {fps}? 24 is usual"))) }
    if let Some(n) = p.figures_every.filter(|n| !(1..=12).contains(n)) { return Err(Error::invalid(format!("`figures_every` {n}? 2 is usual for anime, 1 = off"))) }
    let old: Json = s.doc.scene.props.get(KEY).and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let scripts = scenes_of(beats, &cast_names, &place_names);
    let units = units(s, &scripts, &p, &folder, fps);
    // a look for everything has to see everything
    let setup = if p.setup.iter().flatten().next().is_some() { json!([p.setup, p.cast, p.places]) } else { Value::Null };
    let kept = same_units(s, &units, &old, &p, &setup);

    // ---- away with what is not in the plan any more
    if kept.iter().any(|k| k.is_some()) {
        let stay: Vec<usize> = kept.iter().flatten().copied().collect();
        let was = units_of(&old);
        let names = touched(s, &old);
        for (i, u) in was.iter().enumerate() { if !stay.contains(&i) { forget(s, &names, &strings(&old, "strips"), u.start, u.end)?; } }
        between(s, &names, &strings(&old, "music"))?;
    } else { clean(s, &old)? }
    if old.is_empty() && s.doc.objects.len() == 3 && ["Cube", "Light", "Camera"].iter().all(|n| s.doc.objects.contains_key(*n)) {
        s.sub("object.delete", json!({ "objects": ["Cube", "Light", "Camera"] }))?;
    }
    {
        let sc = s.doc.scene_mut();
        (sc.fps, sc.frame_start, sc.frame_current) = (fps, 1, 1.0);
        // room for everything; cut to length at the end
        let guess: f32 = scripts.iter().flat_map(|t| &t.beats).map(|b| match &b.what { What::Say { text, .. } => 1.5 + 0.09 * text.chars().count() as f32, What::Act { .. } => 3.0, What::Wait(t) => *t, _ => 1.0 }).sum::<f32>() + 2.0 * scripts.len() as f32;
        sc.frame_end = (guess * fps).min(90_000.0) as i32;
        // later runs leave what was set by hand
        if let Some(e) = p.engine.or(old.is_empty().then_some(Engine::Toon)) { (sc.view.view_transform, sc.render.engine) = (super::render::view_after(sc.render.engine, e, sc.view.view_transform), e) }
        let twelve = (old.is_empty() && sc.render.engine == Engine::Toon).then(|| (fps / 12.0).round().max(1.0) as u32);
        sc.figures_every = p.figures_every.or(twelve).unwrap_or(sc.figures_every);
        if let Some([w, h]) = p.size { (sc.render.resolution_x, sc.render.resolution_y, sc.render.resolution_percentage) = (w.clamp(16, 16384), h.clamp(16, 16384), 100) }
    }

    // ---- who and where
    let mut film = Film { fps, every: s.doc.scene.figures_every.max(1) as f32, folder, subtitles: p.subtitles.unwrap_or(true), t: 1.0, before: 1.0, ..Default::default() };
    let mut record = Json::new();
    let of = |k: &str, n: &str| -> Json { old.get(k).and_then(|m| m.get(n)).and_then(|m| m.as_object().cloned()).unwrap_or_default() };
    for (k, now) in [("cast", &cast_names), ("places", &place_names)] {
        // what is no longer in the plan goes
        for (n, r) in old.get(k).and_then(|m| m.as_object()).into_iter().flatten() { if !now.contains(n) { away(s, r)? } }
    }
    let mut made = Json::new();
    for (name, spec) in p.cast.iter().flatten() {
        match cast(s, &film, name, spec, of("cast", name)) {
            Ok(r) => { film.rigs.insert(name.clone(), r["object"].as_str().unwrap_or(name).into()); made.insert(name.clone(), Value::Object(r)); }
            Err(e) => wrong.push(Mistake { line: 0, text: format!("cast \"{name}\""), error: e.to_string() }),
        }
    }
    record.insert("cast".into(), Value::Object(made));
    let several = scripts.iter().map(|t| &t.place).collect::<IndexSet<_>>().len() > 1;
    let mut made = Json::new();
    let mut objects: IndexMap<String, Vec<String>> = IndexMap::new();
    for (i, (name, spec)) in p.places.iter().flatten().enumerate() {
        let others: Vec<String> = objects.values().flatten().cloned().collect();
        match place(s, name, spec, of("places", name), &others, i > 0, several) {
            Ok(r) => {
                objects.insert(name.clone(), strings(&r, "objects"));
                film.marks.insert(name.clone(), spec.get("marks").and_then(|m| m.as_object().cloned()).unwrap_or_default());
                made.insert(name.clone(), Value::Object(r));
            }
            Err(e) => wrong.push(Mistake { line: 0, text: format!("place \"{name}\""), error: e.to_string() }),
        }
    }
    record.insert("places".into(), Value::Object(made));
    if old.get("setup").unwrap_or(&Value::Null) == &setup {
        for k in ["setup_objects", "setup_strips"] { record.insert(k.into(), json!(strings(&old, k))); }
    } else {
        let gone: Vec<String> = strings(&old, "setup_objects").into_iter().filter(|n| s.doc.objects.contains_key(n)).collect();
        if !gone.is_empty() { s.sub("object.delete", json!({ "objects": gone }))?; }
        let gone = strings(&old, "setup_strips");
        drop_strips(s, |x| gone.contains(&x.name));
        let have: IndexSet<String> = s.doc.objects.keys().chain(s.doc.scene.strips.iter().map(|x| &x.name)).cloned().collect();
        for (i, o) in p.setup.iter().flatten().enumerate() { if let Err(e) = run(s, o, false) { wrong.push(Mistake { line: 0, text: format!("setup, step {}", i + 1), error: e.to_string() }) } }
        record.insert("setup_objects".into(), json!(s.doc.objects.keys().filter(|n| !have.contains(*n)).collect::<Vec<_>>()));
        record.insert("setup_strips".into(), json!(s.doc.scene.strips.iter().map(|x| &x.name).filter(|n| !have.contains(*n)).collect::<Vec<_>>()));
    }
    if wrong.iter().any(|w| w.line == 0) { return Ok((None, scripts, wrong)) }
    remarks(s, &mut film, None);

    // ---- act
    let start = s.doc.objects.clone();
    let actions = s.doc.actions.clone();
    let own: IndexSet<String> = { let was = strings(&old, "strips"); s.doc.scene.strips.iter().map(|x| x.name.clone()).filter(|n| !was.contains(n)).collect() };
    let names: Vec<String> = { let mut v = touched(s, &old); v.extend(film.rigs.values().filter(|r| !v.contains(r)).cloned().collect::<Vec<_>>()); v };
    let ours = strings(&old, "strips");
    let was = units_of(&old);
    // what stays goes aside, unless everything before it stays too
    let front = kept.iter().enumerate().take_while(|(i, k)| **k == Some(*i)).count();
    for k in kept.iter().skip(front).flatten() { shift(s, &names, &ours, was[*k].start, was[*k].end, ASIDE)?; }
    film.scenes = scripts.iter().map(|t| Part { place: t.place.clone(), people: t.people.clone(), ..Default::default() }).collect();
    let mut k = 0;
    for (i, u) in units.iter().enumerate() {
        if let Some(j) = kept[i] {
            let (at, u) = (film.t, &was[j]);
            if i >= front { shift(s, &names, &ours, u.start + ASIDE, u.end + ASIDE, at - u.start - ASIDE)?; }
            for p in &u.scenes {
                film.scenes[k] = Part { start: p.start + at - u.start, end: p.end + at - u.start, place: film.scenes[k].place.clone(), people: film.scenes[k].people.clone(), kept: true, ..p.clone() };
                film.t = film.scenes[k].end + 1.0;
                k += 1;
            }
            film.hold = 0.0;
            continue;
        }
        for _ in u.scenes.clone() {
            open(s, &mut film, k, &scripts[k], &objects, &start)?;
            let placed = heads(&scripts[k].beats);
            for (i, b) in scripts[k].beats.iter().enumerate() {
                if placed.contains(&i) { continue }
                let r = beat(s, &mut film, k, i, b);
                remarks(s, &mut film, Some(b.line));
                if let Err(e) = r { film.mistake(b, e) }
                if film.wrong.len() > if check { 60 } else { 7 } { break }
            }
            let spoke = film.said.last().is_some_and(|x| x.scene == k && x.end + 0.3 * fps > film.t);
            // the last word needs a moment
            film.t = (film.t + if spoke { 0.35 * fps } else { 0.0 }).max(film.hold).max(film.scenes[k].start + (0.5 * fps));
            // cuts fall on new drawings
            film.t = (film.t / film.every).ceil() * film.every;
            film.scenes[k].end = film.t;
            // rain and wind belong to their scene
            let part = &film.scenes[k];
            for x in &mut s.doc.scene_mut().strips {
                if !own.contains(&x.name) && x.frame_start >= part.start && x.frame_start <= part.end && x.frame_end > part.end + 1.0 && matches!(x.kind, StripKind::Sound { repeat: true, speech: false, .. }) { x.frame_end = part.end + 1.0 }
            }
            film.t += 1.0;
            k += 1;
        }
    }
    wrong.append(&mut film.wrong);
    if !wrong.is_empty() && !check { return Ok((None, scripts, wrong)) }
    let end = film.scenes.last().map_or(film.t, |p| p.end);
    s.doc.scene_mut().frame_end = end as i32;
    let fresh: Vec<usize> = (0..film.scenes.len()).filter(|i| !film.scenes[*i].kept).collect();
    for i in &fresh {
        if !film.shots.iter().any(|x| x.scene == *i) { let l = coverage(&film, *i); film.shots.extend(l) }
        list_cuts(&mut film, *i, &scripts[*i]);
    }
    if check && !wrong.is_empty() {
        wrong.sort_by_key(|w| w.line);
        return Ok((Some(film), scripts, wrong));
    }

    // ---- eyes, breath, cameras
    for i in &fresh {
        dress(s, &film, *i, &objects, &start);
        faces(s, &mut film, *i)?;
        rest(s, &film, *i)?;
    }
    for r in film.rigs.values() { still(s, r)?; }
    for i in &fresh {
        dress(s, &film, *i, &objects, &start);
        s.doc.scene_mut().frame_current = film.scenes[*i].start;
        cameras(s, &mut film, *i, &scripts[*i])?;
    }
    s.doc.scene_mut().frame_current = 1.0;
    if !film.wrong.is_empty() { let w = std::mem::take(&mut film.wrong); return Ok((check.then_some(film), scripts, w)) }
    if check { return Ok((Some(film), scripts, wrong)) }
    shot::number(s)?;
    let before: IndexSet<String> = s.doc.scene.strips.iter().map(|x| x.name.clone()).collect();
    music(s, &film, end, p.music_volume.unwrap_or(0.35))?;
    visible(s, &film, &objects, &start)?;
    winds(s, &film)?;
    s.doc.scene_mut().frame_end = end as i32;

    // ---- remember
    let mut changed: Json = old.get("changed").and_then(|c| c.as_object().cloned()).filter(|_| kept.iter().any(|k| k.is_some())).unwrap_or_default();
    for (n, o) in &start {
        if changed.contains_key(n) || s.doc.objects.get(n).is_none_or(|now| now == o) { continue }
        let Ok(Value::Object(v)) = serde_json::to_value(&**o) else { continue };
        let mut v: Json = v.into_iter().filter(|(k, _)| FIELDS.contains(&&**k)).collect();
        if let Some(a) = o.animation.action.as_ref() && let Some(a) = actions.get(a) { v.insert("action".into(), json!(&**a)); }
        changed.insert(n.clone(), Value::Object(v));
    }
    let cameras: Vec<String> = shot::cuts(&s.doc).into_iter().map(|c| c.0).collect();
    let born: Vec<&String> = s.doc.objects.keys().filter(|n| !start.contains_key(*n) && !cameras.contains(n)).collect();
    record.insert("born".into(), json!(born));
    record.insert("changed".into(), Value::Object(changed));
    record.insert("setup".into(), setup);
    record.insert("strips".into(), json!(before.iter().filter(|n| !own.contains(*n)).collect::<Vec<_>>()));
    record.insert("music".into(), json!(s.doc.scene.strips.iter().map(|x| &x.name).filter(|n| !before.contains(*n)).collect::<Vec<_>>()));
    record.insert("version".into(), json!(VERSION));
    record.insert("units".into(), json!(units.iter().map(|u| json!({ "key": u.key, "scenes": film.scenes[u.scenes.clone()].iter().map(|p| json!({ "start": p.start, "end": p.end, "rows": p.rows, "shots": p.shots, "music": p.music })).collect::<Vec<_>>() })).collect::<Vec<_>>()));
    record.insert("plan".into(), json!({ "script": p.script, "cast": p.cast, "places": p.places, "setup": p.setup, "fps": fps, "size": p.size, "subtitles": p.subtitles, "music_volume": p.music_volume, "folder": film.folder }));
    s.doc.scene_mut().props.insert(KEY.into(), Value::Object(record));
    Ok((Some(film), scripts, vec![]))
}

// ---------------------------------------------------------------- what can stay

/// Scenes that hang together: somebody stays in the picture, or a thing goes from hand to hand.
struct Unit { scenes: std::ops::Range<usize>, key: String }
struct Was { key: String, start: f32, end: f32, scenes: Vec<Part> }

fn scenes_of(beats: Vec<Beat>, cast: &[String], places: &[String]) -> Vec<Script> {
    let mut v: Vec<Script> = vec![];
    for b in beats {
        if let What::Scene { place } = &b.what {
            let place = place.clone().or_else(|| v.last().and_then(|p| p.place.clone())).or_else(|| places.first().cloned());
            v.push(Script { place, head: Some(b), ..Default::default() });
            continue;
        }
        if v.is_empty() { v.push(Script { place: places.first().cloned(), ..Default::default() }) }
        let t = v.last_mut().unwrap();
        for n in named(&b) { if cast.contains(&n) && !t.people.contains(&n) { t.people.push(n) } }
        t.beats.push(b);
    }
    v
}
/// Every name in a line.
fn named(b: &Beat) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    let all = |v: &mut Vec<String>, m: &Json| for x in m.values() { match x { Value::String(n) => v.push(n.clone()), Value::Array(a) => v.extend(a.iter().filter_map(|x| x.as_str()).map(String::from)), _ => {} } };
    match &b.what {
        What::Place { who, facing, on, .. } => { v.push(who.clone()); v.extend(facing.iter().filter_map(|f| f.as_str()).map(String::from)); v.extend(on.clone()) }
        What::Say { who, to, voice, .. } => { if *voice != Voice::Off { v.extend(who.clone()) } v.extend(to.clone()) }
        What::Act { who, params, .. } => { v.push(who.clone()); all(&mut v, params) }
        What::Shot { params, .. } => all(&mut v, params),
        What::Op { .. } => all(&mut v, &b.extra),
        _ => {}
    }
    v
}
/// The files a line needs.
fn file_of(b: &Beat) -> Option<&String> {
    match &b.what { What::Say { audio, .. } => audio.as_ref(), What::Sound { what } => Some(what), What::Music { what } => what.as_ref(), _ => None }
}
/// Operators in a script that only leave something in their own time.
fn local(op: &str) -> bool {
    ["act.", "subtitle.", "effect.", "sound."].iter().any(|p| op.starts_with(p))
}
fn units(s: &Session, scripts: &[Script], p: &Plan, folder: &Option<std::path::PathBuf>, fps: f32) -> Vec<Unit> {
    let n = scripts.len();
    let hands = |t: &Script| -> IndexSet<String> { t.beats.iter().filter(|b| match &b.what { What::Act { op, .. } => ["act.hold", "act.give"].contains(op), What::Op { op } => ["act.hold", "act.give", "act.release"].contains(&&**op), _ => false }).flat_map(named).collect() };
    let words: Vec<IndexSet<String>> = scripts.iter().map(|t| t.beats.iter().flat_map(named).collect()).collect();
    let mut last: Vec<usize> = (0..n).collect();
    for i in 0..n {
        let h = hands(&scripts[i]);
        for j in i + 1..n {
            let stays = j == i + 1 && scripts[i].place == scripts[j].place && scripts[i].people.iter().any(|w| scripts[j].people.contains(w) && !heads(&scripts[j].beats).iter().any(|b| matches!(&scripts[j].beats[*b].what, What::Place { who, at, on, .. } if who == w && (at.is_some() || on.is_some()))));
            if stays || h.iter().any(|x| words[j].contains(x)) { last[i] = j }
        }
    }
    let (w, h) = p.size.map_or(s.doc.scene.render.size(), |x| (x[0], x[1]));
    let stamp = |f: &String| std::fs::metadata(s.doc.resolve_path(&near(s, folder, f))).map_or("none".into(), |m| format!("{} {:?}", m.len(), m.modified().ok()));
    let key = |r: std::ops::Range<usize>| -> String {
        let mut t = format!("{fps} {} {:.4}", p.subtitles.unwrap_or(true), w as f32 / h.max(1) as f32);
        for x in &scripts[r] {
            let of = |m: &Option<Json>, n: &str| m.as_ref().and_then(|m| m.get(n)).map_or(String::new(), |v| v.to_string());
            t += &format!("\nscene {:?} {}", x.place, x.place.as_ref().map_or(String::new(), |n| of(&p.places, n)));
            for n in &x.people { t += &format!("\n{n} {}", of(&p.cast, n)) }
            for b in &x.beats { t += "\n"; t += &b.text; if let Some(f) = file_of(b) { t += &stamp(f) } }
        }
        format!("{:016x}", seed_of(&t))
    };
    let mut v = vec![];
    let mut a = 0;
    while a < n {
        let mut b = a;
        let mut i = a;
        while i <= b { b = b.max(last[i]); i += 1 }
        v.push(Unit { scenes: a..b + 1, key: key(a..b + 1) });
        a = b + 1;
    }
    v
}
fn units_of(old: &Json) -> Vec<Was> {
    #[derive(Deserialize)]
    struct Saved { start: f32, end: f32, rows: Vec<Row>, shots: Vec<Cut>, music: Vec<(f32, Option<String>, Json)> }
    old.get("units").and_then(|u| u.as_array()).into_iter().flatten().filter_map(|u| {
        let scenes: Vec<Saved> = serde_json::from_value(u["scenes"].clone()).ok()?;
        Some(Was { key: u["key"].as_str()?.into(), start: scenes.first()?.start, end: scenes.last()?.end, scenes: scenes.into_iter().map(|x| Part { start: x.start, end: x.end, rows: x.rows, shots: x.shots, music: x.music, ..Default::default() }).collect() })
    }).collect()
}
/// The scene that is being shot, first and last frame.
const NOW: &str = "genga_scene_now";
/// First and last frame of the scene of a film that a frame belongs to.
pub(super) fn scene_of(doc: &Doc, frame: f32) -> Option<(f32, f32)> {
    if let Some(v) = doc.scene.props.get(NOW) { return Some((v[0].as_f64()? as f32, v[1].as_f64()? as f32)) }
    let film = doc.scene.props.get(KEY)?.as_object()?.clone();
    units_of(&film).into_iter().flat_map(|u| u.scenes).map(|p| (p.start, p.end)).find(|p| p.0 <= frame && frame <= p.1)
}
/// What the lines of the script do between two frames of the film: what, first and last frame.
pub(super) fn told(doc: &Doc, a: f32, b: f32) -> Vec<(Value, f32, f32)> {
    let film: Json = doc.scene.props.get(KEY).and_then(|v| v.as_object().cloned()).unwrap_or_default();
    units_of(&film).into_iter().flat_map(|u| u.scenes).flat_map(|p| p.rows.into_iter().map(move |r| (Value::Object(r.what), p.start + r.start, p.start + r.end))).filter(|r| r.1 <= b && r.2 >= a).collect()
}
/// For every unit the one of the last time that is the same and can stay.
fn same_units(s: &Session, units: &[Unit], old: &Json, p: &Plan, setup: &Value) -> Vec<Option<usize>> {
    let none = vec![None; units.len()];
    // an operator that may have changed anything: everything anew
    let free = |script: Option<&Value>| script.is_some_and(|v| v.to_string().split("\"op").skip(1).any(|r| !local(r.trim_start_matches(['\\', '"', ':', ' ']))));
    if old.get("version") != Some(&json!(VERSION)) || old.get("setup") != Some(setup) || free(p.script.as_ref()) || free(old.get("plan").and_then(|p| p.get("script"))) { return none }
    // whoever is made anew has nothing left of the last time
    let lost = |k: &str, now: &Option<Json>| old.get(k).and_then(|m| m.as_object()).into_iter().flatten().any(|(n, r)| now.as_ref().and_then(|m| m.get(n)) == r.get("spec") && r["objects"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).any(|o| !s.doc.objects.contains_key(o)));
    if lost("cast", &p.cast) || lost("places", &p.places) { return none }
    let was = units_of(old);
    let mut next = 0;
    units.iter().map(|u| {
        let i = (next..was.len()).find(|i| was[*i].key == u.key && was[*i].scenes.len() == u.scenes.len())?;
        next = i + 1;
        Some(i)
    }).collect()
}
/// Objects that acting has put something on.
fn touched(s: &Session, old: &Json) -> Vec<String> {
    let mut v: Vec<String> = old.get("changed").and_then(|c| c.as_object()).into_iter().flatten().map(|x| x.0.clone()).collect();
    for r in old.get("cast").and_then(|c| c.as_object()).into_iter().flatten().filter_map(|c| c.1["object"].as_str()) { if !v.iter().any(|x| x == r) { v.push(r.into()) } }
    v.retain(|n| s.doc.objects.contains_key(n));
    v
}
/// Whether a clip belongs to the time from `a` to `b`: hands close a little before a scene begins.
fn within(from: f32, to: f32, a: f32, b: f32) -> bool {
    let t = (from + 4.0).min((from + to) / 2.0);
    t >= a && t <= b
}
fn forget(s: &mut Session, names: &[String], strips: &[String], a: f32, b: f32) -> Result<()> {
    for n in names {
        drop_clips(&mut s.doc, n, |layer, c| rank(layer) != rank("Life") && within(c.frame_start, c.frame_end, a, b))?;
        let Some(act) = s.doc.objects[n].animation.action.clone() else { continue };
        let x = s.doc.action_mut(&act)?;
        let mut off = vec![];
        for c in &mut x.fcurves {
            let had = c.keyframes.len();
            c.keyframes.retain(|k| k.frame < a || k.frame > b);
            // nobody holds it any more
            if c.data_path.ends_with("].influence") && c.keyframes.len() < had && c.keyframes.iter().all(|k| k.value < 0.5) { off.push(c.data_path.clone()); c.keyframes.clear() }
        }
        x.fcurves.retain(|c| !c.keyframes.is_empty());
        let empty = x.fcurves.is_empty();
        let o = s.doc.object_mut(n)?;
        o.constraints.retain(|c| !off.contains(&format!("constraints[{}].influence", props::quote(&c.name))));
        if empty { o.animation.action = None; s.doc.detach(Kind::Action, &act); }
    }
    let gone = |x: &Strip| strips.contains(&x.name) && x.frame_start >= a && x.frame_start <= b;
    drop_strips(s, gone);
    for (n, at) in shot::cuts(&s.doc) { if at >= a && at <= b { shot::drop_shot(s, &n)? } }
    Ok(())
}
fn drop_strips(s: &mut Session, gone: impl Fn(&Strip) -> bool) {
    let sounds: Vec<String> = s.doc.scene.strips.iter().filter(|x| gone(x)).filter_map(|x| match &x.kind { StripKind::Sound { sound, .. } => Some(sound.clone()), _ => None }).collect();
    s.doc.scene_mut().strips.retain(|x| !gone(x));
    if sounds.is_empty() { return }
    let free: Vec<String> = s.doc.orphans().into_iter().filter(|(k, n)| *k == Kind::Sound && sounds.contains(n)).map(|x| x.1).collect();
    for n in free { s.doc.detach(Kind::Sound, &n); }
}
/// What belongs to no scene alone: music, the sky, who is there when.
fn between(s: &mut Session, names: &[String], music: &[String]) -> Result<()> {
    drop_strips(s, |x| music.contains(&x.name));
    s.doc.scene_mut().world_cuts.clear();
    let hidden: Vec<String> = s.doc.objects.iter().filter(|(_, o)| o.animation.action.is_some()).map(|x| x.0.clone()).filter(|n| names.contains(n) || s.doc.actions[s.doc.objects[n].animation.action.as_ref().unwrap()].fcurves.iter().all(|c| c.data_path.starts_with("hide_"))).collect();
    for n in hidden {
        let act = s.doc.objects[&n].animation.action.clone().unwrap();
        let x = s.doc.action_mut(&act)?;
        x.fcurves.retain(|c| !c.data_path.starts_with("hide_"));
        if x.fcurves.is_empty() { s.doc.object_mut(&n)?.animation.action = None; s.doc.detach(Kind::Action, &act); }
    }
    Ok(())
}
/// Everything of a time goes somewhere else in the film.
fn shift(s: &mut Session, names: &[String], strips: &[String], a: f32, b: f32, by: f32) -> Result<()> {
    if by == 0.0 { return Ok(()) }
    for n in names {
        if !s.doc.objects.contains_key(n) { continue }
        if s.doc.objects[n].animation.nla_tracks.iter().any(|t| rank(&t.name) != rank("Life") && t.strips.iter().any(|c| within(c.frame_start, c.frame_end, a, b))) {
            for t in &mut s.doc.object_mut(n)?.animation.nla_tracks {
                if rank(&t.name) == rank("Life") { continue }
                for c in &mut t.strips { if within(c.frame_start, c.frame_end, a, b) { c.frame_start += by; c.frame_end += by } }
                t.strips.sort_by(|x, y| x.frame_start.total_cmp(&y.frame_start));
            }
        }
        if let Some(act) = s.doc.objects[n].animation.action.clone() { shift_keys(s, &act, a, b, by)? }
    }
    for x in &mut s.doc.scene_mut().strips { if strips.contains(&x.name) && x.frame_start >= a && x.frame_start <= b { x.frame_start += by; x.frame_end += by } }
    for (n, at) in shot::cuts(&s.doc) { if at >= a && at <= b { for act in shot::shift(s, &n, by)? { shift_keys(s, &act, a, b, by)? } } }
    Ok(())
}
fn shift_keys(s: &mut Session, action: &str, a: f32, b: f32, by: f32) -> Result<()> {
    if !s.doc.actions[action].fcurves.iter().any(|c| c.keyframes.iter().any(|k| k.frame >= a && k.frame <= b)) { return Ok(()) }
    for c in &mut s.doc.action_mut(action)?.fcurves {
        for k in &mut c.keyframes { if k.frame >= a && k.frame <= b { k.frame += by; k.handle_left[0] += by; k.handle_right[0] += by } }
        c.keyframes.sort_by(|x, y| x.frame.total_cmp(&y.frame));
        // held from its first key on, not before
        if c.data_path.ends_with("].influence") && let Some(k) = c.keyframes.first().filter(|k| k.value > 0.5 && k.frame > 1.0).cloned() { c.keyframes.insert(0, Keyframe { frame: 1.0, value: 0.0, ..k }) }
    }
    Ok(())
}

fn strings(v: &Json, k: &str) -> Vec<String> {
    v.get(k).and_then(|v| v.as_array()).into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
}
/// The plan with its file read, and with everything that was not said as it was the last time.
fn complete(s: &mut Session, mut p: Plan) -> Result<(Plan, Option<std::path::PathBuf>)> {
    let mut folder = None;
    if let Some(f) = p.path.take() {
        let path = s.doc.resolve_path(&f);
        let text = std::fs::read_to_string(&path).map_err(|e| Error::io(&path, e))?;
        folder = std::path::absolute(&path).ok().and_then(|p| p.parent().map(|p| p.to_path_buf()));
        if f.ends_with(".json") {
            let q: Plan = serde_json::from_str(&text).map_err(|e| Error::invalid(format!("{f}: {e}")))?;
            p = Plan { script: p.script.or(q.script), path: None, cast: p.cast.or(q.cast), places: p.places.or(q.places), setup: p.setup.or(q.setup), fps: p.fps.or(q.fps), figures_every: p.figures_every.or(q.figures_every), size: p.size.or(q.size), engine: p.engine.or(q.engine), subtitles: p.subtitles.or(q.subtitles), music_volume: p.music_volume.or(q.music_volume) };
        } else { p.script = Some(Value::String(text)) }
    }
    if let Some(o) = s.doc.scene.props.get(KEY).and_then(|v| v.get("plan")).cloned() {
        let folder_was = o["folder"].as_str().map(std::path::PathBuf::from);
        let get = |k: &str| o.get(k).filter(|v| !v.is_null()).cloned();
        let map = |k: &str| get(k).and_then(|v| v.as_object().cloned());
        p.script = p.script.or_else(|| get("script"));
        p.cast = p.cast.or_else(|| map("cast"));
        p.places = p.places.or_else(|| map("places"));
        p.setup = p.setup.or_else(|| get("setup").and_then(|v| v.as_array().cloned()));
        p.fps = p.fps.or_else(|| get("fps").and_then(|v| v.as_f64()).map(|v| v as f32));
        p.subtitles = p.subtitles.or_else(|| get("subtitles").and_then(|v| v.as_bool()));
        p.music_volume = p.music_volume.or_else(|| get("music_volume").and_then(|v| v.as_f64()).map(|v| v as f32));
        folder = folder.or(folder_was);
    }
    Ok((p, folder))
}
/// An operator written as {"op": ..., parameters}.
fn run(s: &mut Session, o: &Value, keep: bool) -> Result<Value> {
    let Some(m) = o.as_object() else { return Err(Error::invalid(format!("{} is not an operator like {{\"op\": \"object.add\", \"type\": \"cube\"}}", short(&o.to_string())))) };
    let mut m = m.clone();
    let Some(Value::String(op)) = m.remove("op") else { return Err(Error::invalid(format!("{} has no \"op\"", short(&o.to_string())))) };
    if keep && op == "light.rig" { m.entry("keep").or_insert(json!(true)); }
    if op == "film.plan" { return Err(Error::invalid("a plan cannot hold itself")) }
    s.sub(&op, Value::Object(m)).map_err(|e| Error::invalid(format!("{op}: {e}")))
}

// ---------------------------------------------------------------- made again

fn clean(s: &mut Session, old: &Json) -> Result<()> {
    if old.is_empty() { return Ok(()) }
    for n in shot::cuts(&s.doc).into_iter().map(|c| c.0) { if s.doc.objects.contains_key(&n) { shot::drop_shot(s, &n)?; } }
    let strips: Vec<String> = ["strips", "music"].iter().flat_map(|k| strings(old, k)).collect();
    drop_strips(s, |x| strips.contains(&x.name));
    s.doc.scene_mut().world_cuts.clear();
    let mut loose: IndexSet<String> = IndexSet::new();
    for (n, saved) in old.get("changed").and_then(|c| c.as_object()).into_iter().flatten() {
        let (Some(o), Some(saved)) = (s.doc.objects.get(n), saved.as_object()) else { continue };
        let mut v = serde_json::to_value(&**o).map_err(|e| Error::other(e.to_string()))?;
        loose.extend(o.animation.action.iter().cloned());
        loose.extend(o.animation.nla_tracks.iter().flat_map(|t| &t.strips).map(|x| x.action.clone()));
        let m = v.as_object_mut().unwrap();
        for k in FIELDS { match saved.get(*k) { Some(x) => { m.insert(k.to_string(), x.clone()); } None => { m.remove(*k); } } }
        let back: Object = serde_json::from_value(v).map_err(|e| Error::other(format!("\"{n}\": {e}")))?;
        if let (Some(a), Some(v)) = (&back.animation.action, saved.get("action")) && let Ok(x) = serde_json::from_value(v.clone()) && s.doc.actions.contains_key(a) { *s.doc.action_mut(a)? = x }
        *s.doc.object_mut(n)? = back;
    }
    let free: Vec<String> = s.doc.orphans().into_iter().filter(|(k, n)| *k == Kind::Action && loose.contains(n)).map(|x| x.1).collect();
    for n in free { s.doc.detach(Kind::Action, &n); }
    let born: Vec<String> = strings(old, "born").into_iter().filter(|n| s.doc.objects.contains_key(n)).collect();
    if !born.is_empty() { s.sub("object.delete", json!({ "objects": born }))?; }
    Ok(())
}
/// Delete what was made for a member of the cast or a place.
fn away(s: &mut Session, r: &Value) -> Result<()> {
    if r["made"] != true { return Ok(()) }
    let v: Vec<String> = r["objects"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).filter(|n| s.doc.objects.contains_key(*n)).map(String::from).collect();
    if !v.is_empty() { s.sub("object.delete", json!({ "objects": v, "children": true }))?; }
    if let Some(w) = r["world"].as_str() && s.doc.scene.world.as_deref() != Some(w) { s.doc.detach(Kind::World, w); }
    Ok(())
}
fn near(s: &Session, folder: &Option<std::path::PathBuf>, f: &str) -> String {
    if s.doc.resolve_path(f).exists() { return f.into() }
    match folder.as_ref().map(|d| d.join(f)).filter(|p| p.exists()) { Some(p) => p.to_string_lossy().into_owned(), None => f.into() }
}
fn cast(s: &mut Session, film: &Film, name: &str, spec: &Value, old: Json) -> Result<Json> {
    let known = |s: &Session, n: &str| find(&s.doc, n).ok();
    if let Some(o) = old.get("object").and_then(|o| o.as_str()) && old.get("spec") == Some(spec) && known(s, o).is_some() { return Ok(old) }
    away(s, &Value::Object(old))?;
    let model = |f: &str| f.rsplit_once('.').is_some_and(|(_, e)| ["vrm", "glb", "gltf", "fbx", "blend", "bvh", "dae", "genga"].contains(&&*e.to_lowercase()));
    let mut m = match spec {
        Value::Object(m) => m.clone(),
        Value::String(n) if known(s, n).is_some() && s.doc.objects.contains_key(n) => Map::from_iter([("object".to_string(), json!(n))]),
        Value::String(n) if model(n) => Map::from_iter([("file".to_string(), json!(n))]),
        Value::String(n) => Map::from_iter([("preset".to_string(), json!(n))]),
        Value::Null => Map::new(),
        _ => return Err(Error::invalid("pass what character.create takes, {\"file\": \"ken.vrm\"} or the name of a character that is there")),
    };
    let step = m.remove("step").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
    let mut made = true;
    let rig = if let Some(o) = m.get("object").and_then(|o| o.as_str()) {
        made = false;
        find(&s.doc, o)?
    } else if let Some(f) = m.remove("file") {
        let f = near(s, &film.folder, f.as_str().ok_or_else(|| Error::invalid("`file` is a path"))?);
        let have: IndexSet<String> = s.doc.objects.keys().cloned().collect();
        m.insert("path".into(), json!(f));
        s.sub("file.import", Value::Object(m))?;
        let new = s.doc.objects.iter().find(|(n, o)| !have.contains(*n) && matches!(o.data, ObjectData::Armature(_))).map(|x| x.0.clone()).ok_or_else(|| Error::invalid(format!("{f} holds no character with a skeleton")))?;
        if new == name || s.doc.objects.contains_key(name) { new } else { s.doc.rename(Kind::Object, &new, name)? }
    } else {
        m.entry("name").or_insert(json!(name));
        let v = s.sub("character.create", Value::Object(m))?;
        v["name"].as_str().ok_or_else(|| Error::other("character.create gave no name"))?.to_string()
    };
    Figure::new(&s.doc, &rig)?;
    s.doc.object_mut(&rig)?.animation.step = step;
    let all = s.doc.with_descendants(&rig);
    Ok(Map::from_iter([("spec".to_string(), spec.clone()), ("object".to_string(), json!(rig)), ("made".to_string(), json!(made)), ("objects".to_string(), json!(all))]))
}
fn place(s: &mut Session, name: &str, spec: &Value, old: Json, others: &[String], keep: bool, several: bool) -> Result<Json> {
    let same = old.get("spec") == Some(spec) && strings(&old, "objects").iter().any(|o| s.doc.objects.contains_key(o));
    if same { return Ok(old) }
    away(s, &Value::Object(old))?;
    let mut r = Map::from_iter([("spec".to_string(), spec.clone())]);
    let there = |s: &Session, n: &str| -> Result<Vec<String>> {
        if s.doc.collections.contains_key(n) { Ok(s.doc.collection_objects(n)) } else { s.doc.object(n)?; Ok(s.doc.with_descendants(n)) }
    };
    let mut objects: Vec<String> = vec![];
    let build = match spec {
        Value::Array(v) => v.clone(),
        Value::String(n) => { objects = there(s, n)?; vec![] }
        Value::Object(m) => {
            if let Some(k) = m.keys().find(|k| !["build", "marks", "objects"].contains(&&***k)) { return Err(Error::invalid(format!("\"{k}\" has no meaning here; a place has \"build\": [operators], \"marks\": {{\"door\": [x, y]}}, \"objects\": [what is there already]"))) }
            for n in strings(m, "objects") { objects.extend(there(s, &n)?) }
            m.get("build").and_then(|b| b.as_array().cloned()).unwrap_or_default()
        }
        Value::Null => vec![],
        _ => return Err(Error::invalid("a place is {\"build\": [operators], \"marks\": {...}}")),
    };
    // the others are not there while this one is built
    let was: Vec<(String, bool, bool)> = others.iter().filter_map(|n| s.doc.objects.get(n).map(|o| (n.clone(), o.hide_viewport, o.hide_render))).collect();
    for (n, ..) in &was { let o = s.doc.object_mut(n)?; (o.hide_viewport, o.hide_render) = (true, true) }
    let have: IndexSet<String> = s.doc.objects.keys().cloned().collect();
    let base = s.doc.scene.world.clone();
    if several {
        let w = s.doc.add_world(&format!("World {name}"), World::default());
        r.insert("world".into(), json!(w));
        s.doc.scene_mut().world = Some(w);
    }
    for (i, o) in build.iter().enumerate() { run(s, o, keep).map_err(|e| Error::invalid(format!("step {}: {e}", i + 1)))?; }
    if several && keep { s.doc.scene_mut().world = base }
    for (n, a, b) in was { if let Ok(o) = s.doc.object_mut(&n) { (o.hide_viewport, o.hide_render) = (a, b) } }
    let made = objects.is_empty();
    objects.extend(s.doc.objects.keys().filter(|n| !have.contains(*n)).cloned());
    r.insert("made".into(), json!(made));
    r.insert("objects".into(), json!(objects));
    Ok(r)
}

// ---------------------------------------------------------------- scenes

/// The lines of a scene that say where everybody is at its beginning.
fn heads(beats: &[Beat]) -> IndexSet<usize> {
    beats.iter().enumerate().take_while(|(_, b)| !matches!(b.what, What::Say { .. } | What::Act { .. } | What::Wait(_))).filter(|(_, b)| matches!(b.what, What::Place { .. })).map(|x| x.0).collect()
}
/// Only what belongs to a scene is there while it is worked on.
fn dress(s: &mut Session, film: &Film, k: usize, places: &IndexMap<String, Vec<String>>, start: &IndexMap<String, std::sync::Arc<Object>>) {
    let part = &film.scenes[k];
    let mut show: IndexMap<String, bool> = IndexMap::new();
    for (p, objects) in places { for n in objects { *show.entry(n.clone()).or_default() |= Some(p) == part.place.as_ref() } }
    for (c, rig) in &film.rigs {
        let here = part.people.contains(c);
        for n in s.doc.with_descendants(rig) { if n != *rig { show.insert(n, here); } }
        // what somebody carries comes along
        let mine = format!("held by {rig}");
        if here { for (n, o) in &s.doc.objects { if o.constraints.iter().any(|c| c.name.starts_with(&mine)) { show.insert(n.clone(), true); } } }
    }
    for (n, here) in show {
        let was = start.get(&n).map_or((false, false), |o| (o.hide_viewport, o.hide_render));
        if let Ok(o) = s.doc.object_mut(&n) { (o.hide_viewport, o.hide_render) = (was.0 || !here, was.1 || !here) }
    }
}
fn mark(film: &Film, k: usize, n: &str) -> Option<Value> {
    let m = film.marks.get(film.scenes[k].place.as_ref()?)?;
    m.iter().find(|(x, _)| x.eq_ignore_ascii_case(n)).map(|x| x.1.clone())
}
/// A name of the script as the operators know it: object of a character, coordinates of a mark.
fn real(film: &Film, k: usize, v: &Value) -> Value {
    match v {
        Value::String(n) => film.rigs.get(n).map(|r| json!(r)).or_else(|| mark(film, k, n)).unwrap_or_else(|| v.clone()),
        Value::Array(a) => json!(a.iter().map(|x| real(film, k, x)).collect::<Vec<_>>()),
        v => v.clone(),
    }
}
fn spot_of(v: &Value) -> Result<Spot> {
    serde_json::from_value(v.clone()).map_err(|_| Error::invalid(format!("{v} is not a place")))
}
/// Put somebody somewhere, without a way there. What arms and face did before ends.
fn put(s: &mut Session, rig: &str, frame: f32, at: Vec3, yaw: f32, how: Option<&str>) -> Result<()> {
    let f = ready(s, Some(rig))?;
    for t in &mut s.doc.object_mut(rig)?.animation.nla_tracks { if !matches!(rank(&t.name).map(|r| LAYERS[r]), None | Some("Body" | "Carry" | "Grip" | "Life")) { finish(&mut t.strips, frame - 1.0, 0.0) } }
    let ground = Stage::new(s).ground(at + Vec3::Z * 0.6).map_or(at.z, |g| g.0);
    let base = Stance { at: at.with_z(ground), yaw, ..f.at_rest() };
    let mut st = strike(&f, &at_ease(&f, &base), &pose("stand")?)?;
    if let Some(p) = how { st = strike(&f, &st, &pose(p)?)? }
    lay_body(s, &f, frame, &[st.clone(), st], how.unwrap_or("stand"))?;
    settle(s, &f, frame, frame + 1.0)
}
fn open(s: &mut Session, film: &mut Film, k: usize, script: &Script, places: &IndexMap<String, Vec<String>>, start: &IndexMap<String, std::sync::Arc<Object>>) -> Result<()> {
    let t = film.t.max(film.hold).round();
    (film.t, film.before, film.fresh, film.hold) = (t, t, true, t);
    film.scenes[k].start = t;
    film.scenes[k].end = f32::MAX;
    dress(s, film, k, places, start);
    let head = heads(&script.beats);
    let mut at: IndexMap<String, (Vec3, Beat)> = IndexMap::new();
    let mut late = vec![];
    for i in head {
        let b = &script.beats[i];
        let What::Place { who, at: Some(x), .. } = &b.what else { late.push(i); continue };
        let x = real(film, k, x);
        match point(s, &x) { Ok(p) => { at.insert(who.clone(), (p, b.clone())); } Err(e) => film.mistake(b, e) }
    }
    // those of whom nothing is said
    let people = film.scenes[k].people.clone();
    let stays = |n: &String| k > 0 && film.scenes[k - 1].place == film.scenes[k].place && film.scenes[k - 1].people.contains(n);
    let sits: Vec<&String> = late.iter().filter_map(|b| match &script.beats[*b].what { What::Place { who, on: Some(_), .. } => Some(who), _ => None }).collect();
    let free: Vec<String> = people.iter().filter(|n| !at.contains_key(*n) && !stays(n) && !sits.contains(n)).cloned().collect();
    if free.len() > 0 && (free.len() > 1 || !at.is_empty()) {
        film.notes.insert(format!("scene {}{}: nothing says where {} is; write `{} at [x, y] facing Name`", k + 1, script.head.as_ref().map_or(String::new(), |h| format!(" (line {})", h.line)), free.join(" and "), free[0]));
    }
    let taken = at.len();
    let mut spots: IndexMap<String, (Vec3, Option<Beat>)> = at.into_iter().map(|(n, (p, b))| (n, (p, Some(b)))).collect();
    for (i, n) in free.iter().enumerate() {
        let x = (i as f32 - (free.len() - 1) as f32 / 2.0) * 1.2 + if taken > 0 { 1.2 * free.len() as f32 } else { 0.0 };
        spots.insert(n.clone(), (vec3(x, 0.0, 0.0), None));
    }
    let all: Vec<(String, Vec3)> = spots.iter().map(|(n, p)| (n.clone(), p.0)).collect();
    for (n, (p, b)) in &spots {
        let other = all.iter().filter(|o| o.0 != *n).min_by(|a, b| a.1.distance(*p).total_cmp(&b.1.distance(*p)));
        let (mut yaw, mut how, mut seat) = (other.filter(|o| o.1.distance(*p) < 5.0 && b.is_none()).map_or(0.0, |o| yaw_of(o.1 - *p)), None, None);
        if let Some(b @ Beat { what: What::Place { facing, pose, on, .. }, .. }) = b {
            how = pose.clone();
            seat = on.clone();
            match facing {
                Some(Value::Number(d)) => yaw = (d.as_f64().unwrap_or(0.0) as f32).to_radians(),
                Some(v) => {
                    let to = match v.as_str().and_then(|n| all.iter().find(|a| a.0 == n)) { Some(a) => Ok(a.1), None => point(s, &real(film, k, v)) };
                    match to { Ok(q) => yaw = yaw_of(q - *p), Err(e) => film.mistake(b, e) }
                }
                None => {}
            }
        }
        let rig = film.rigs[n].clone();
        put(s, &rig, t, *p, yaw, how.as_deref())?;
        if let Some(o) = seat { let r = s.sub("act.sit", json!({ "character": rig, "on": o, "at_once": true, "frame_start": t })); if let (Err(e), Some(b)) = (r, b) { film.mistake(b, e) } }
    }
    for i in late {
        let b = &script.beats[i];
        if let Err(e) = beat(s, film, k, i, b) { film.mistake(b, e) }
    }
    (film.t, film.before, film.fresh) = (t, t, true);
    Ok(())
}
/// Coordinates of a place in the script: a point, or in front of an object.
fn point(s: &mut Session, v: &Value) -> Result<Vec3> {
    match v {
        Value::Array(a) => { let f = |i: usize| a.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32; Ok(vec3(f(0), f(1), f(2))) }
        Value::String(n) => {
            if let Ok(r) = find(&s.doc, n) && s.doc.objects.contains_key(n) { let f = Figure::new(&s.doc, &r)?; let t = s.doc.scene.frame_current; return Ok(now(s, &f, t, Some("Body"))?.at) }
            if !s.doc.objects.contains_key(n) && !s.doc.collections.contains_key(n) { return Err(Error::not_found("object or mark", n, s.doc.objects.keys().map(|k| &**k))) }
            let b = s.bounds(n)?;
            Ok(b.center().with_y(b.min.y - 0.35).with_z(b.min.z))
        }
        v => Err(Error::invalid(format!("{v} is not a place"))),
    }
}

// ---------------------------------------------------------------- beats

fn beat(s: &mut Session, film: &mut Film, k: usize, i: usize, b: &Beat) -> Result<()> {
    let fps = film.fps;
    let mut start = match b.with { Some(o) => (film.before + o * fps).max(film.scenes[k].start), None => film.t }.round();
    let fresh = std::mem::take(&mut film.fresh);
    let mut end = start;
    let set = |m: &mut Json, x: &Json| m.extend(x.clone());
    // what the answers say about this line
    let mut told = Json::new();
    let mut pause = 0.0;
    match &b.what {
        What::Scene { .. } => {}
        What::Shot { params, seconds } => {
            if b.with.is_none() { start = start.max(film.hold); film.t = start }
            let mut q = params.clone();
            set(&mut q, &b.extra);
            film.shots.retain(|x| x.start < start || x.scene != k);
            if let Some(r) = &b.source { q.insert("ref".into(), r.clone()); }
            film.shots.push(Shown { start, scene: k, params: q, beat: Some(i) });
            film.hold = start + (seconds.unwrap_or(0.0) * fps).round();
            film.fresh = b.with.is_none();
            film.before = start;
            return Ok(());
        }
        What::Place { who, at, facing, on, pose } => {
            let rig = film.rigs[who].clone();
            let f = ready(s, Some(&rig))?;
            let was = now(s, &f, start, Some("Body"))?;
            let p = match at { Some(v) => point(s, &real(film, k, v))?, None => was.at };
            let yaw = match facing { Some(Value::Number(d)) => (d.as_f64().unwrap_or(0.0) as f32).to_radians(), Some(v) => { s.doc.scene_mut().frame_current = start; let q = point(s, &real(film, k, v))?; yaw_of(q - p) } None => was.yaw };
            told.insert("who".into(), json!(who));
            told.insert("does".into(), json!("is there"));
            if at.is_some() || on.is_none() { put(s, &rig, start, p, yaw, pose.as_deref())? }
            if let Some(o) = on { let v = s.sub("act.sit", json!({ "character": rig, "on": o, "at_once": true, "frame_start": start }))?; let _ = v; }
            end = start + 1.0;
        }
        What::Say { who, text, audio, feeling, to, voice } => {
            if fresh { start += (0.25 * fps).round() }
            let audio = audio.as_ref().map(|a| near(s, &film.folder, a));
            for (n, v) in [("who", json!(who)), ("says", json!(text)), ("sound", json!(audio))] { told.insert(n.into(), v); }
            if let Some(t) = to { told.insert("to".into(), json!(t)); }
            if let Some(t) = feeling { told.insert("feeling".into(), json!(t)); }
            if *voice != Voice::Normal { told.insert("voice".into(), json!(format!("{voice:?}").to_lowercase())); }
            // a file that will come later: as long as the text needs
            let audio = audio.filter(|a| {
                let there = s.doc.sounds.contains_key(a) || s.doc.resolve_path(a).exists();
                if !there { told.insert("missing".into(), json!(true)); }
                there
            });
            if audio.is_none() && text.is_empty() { return Err(Error::invalid("the sound file does not exist, and there is no text to go by")) }
            let strong = feeling.is_some() && text.contains(['!', '?']) || *voice == Voice::Shout || matches!(feeling.as_deref(), Some("cry" | "crying" | "scared" | "furious" | "desperate"));
            if let (Some(w), true) = (who, *voice != Voice::Off) {
                let mut q = Map::from_iter([("character".to_string(), json!(film.rigs[w])), ("frame_start".to_string(), json!(start)), ("subtitle".to_string(), json!(film.subtitles))]);
                if !text.is_empty() { q.insert("text".into(), json!(text)); }
                if let Some(a) = audio { q.insert("audio".into(), json!(a)); }
                if let Some(a) = feeling { q.insert("emotion".into(), json!(a)); }
                match voice { Voice::Whisper => { q.insert("mouth".into(), json!(0.6)); q.insert("gestures".into(), json!(0.15)); } Voice::Shout => { q.insert("mouth".into(), json!(1.3)); q.insert("gestures".into(), json!(0.85)); } _ => {} }
                set(&mut q, &b.extra);
                let v = s.sub("act.say", Value::Object(q))?;
                end = last(&v, start);
                film.said.push(Spoken { start, end, who: w.clone(), to: to.clone().filter(|t| film.rigs.contains_key(t)), strong, scene: k });
            } else {
                let mut long = speech::speak(speech::read(text, speech::Language::guess(text)), 1.0).length;
                if let Some(a) = audio {
                    let known = s.doc.sounds.contains_key(&a);
                    let v = s.sub("sound.add", json!({ if known { "sound" } else { "path" }: a, "frame": start, "speech": true }))?;
                    if let Some(n) = v["sound"].as_str() { long = genga_video::load(&s.doc, n)?.seconds() as f32 }
                }
                end = start + (long * fps).ceil();
                if film.subtitles && !text.is_empty() { s.sub("subtitle.add", json!({ "text": text, "frame_start": start, "frame_end": end }))?; }
            }
            // a breath before the next one speaks
            pause = (0.14 * fps).round();
        }
        What::Act { who, op, params } => {
            told.insert("who".into(), json!(who));
            told.insert("does".into(), json!(op));
            told.extend(params.clone());
            end = act(s, film, k, who, op, params, &b.extra, start)?
        }
        What::Wait(t) => { told.insert("wait".into(), json!(t)); end = start + (t * fps).round() }
        What::Text { style, text, seconds } => {
            told.insert(style.to_string(), json!(text));
            let z = start + (seconds.unwrap_or(2.8) * fps).round();
            let mut q = Map::from_iter([("text".to_string(), json!(text)), ("style".to_string(), json!(style)), ("frame_start".to_string(), json!(start)), ("frame_end".to_string(), json!(z)), ("fade_in".to_string(), json!((0.4 * fps).round())), ("fade_out".to_string(), json!((0.4 * fps).round()))]);
            set(&mut q, &b.extra);
            s.sub("subtitle.add", Value::Object(q))?;
            if *style == "title" { end = z }
        }
        What::Music { what } => {
            if let Some(w) = what { if !w.contains('.') { genga_video::mood(w)?; } }
            told.insert("music".into(), json!(what));
            let at = start - film.scenes[k].start;
            let file = what.as_ref().map(|w| near(s, &film.folder, w));
            film.scenes[k].music.push((at, file, b.extra.clone()));
        }
        What::Sound { what } => {
            told.insert("sound".into(), json!(what));
            let file = what.contains('.') || s.doc.sounds.contains_key(what);
            let mut q = Map::from_iter([("frame".to_string(), json!(start)), (if s.doc.sounds.contains_key(what) { "sound" } else if file { "path" } else { "kind" }.to_string(), json!(if file { near(s, &film.folder, what) } else { what.clone() }))]);
            // makes room for speech
            q.insert("duck".into(), json!(true));
            set(&mut q, &b.extra);
            s.sub(if file { "sound.add" } else { "sound.make" }, Value::Object(q))?;
        }
        What::Effect { name, seconds } => {
            told.insert("effect".into(), json!(name));
            let long = seconds.unwrap_or(match &**name { "flash" => 0.25, "impact_frame" | "impact" => 0.17, "shake" => 0.5, "fade_in" | "fade_out" => 1.0, _ => 1.0 });
            let z = start + (long * fps).round().max(1.0);
            // the last picture is black too
            let z = if name == "fade_out" { z + 1.0 } else { z };
            let mut q = Map::from_iter([("effect".to_string(), json!(name)), ("frame_start".to_string(), json!(start)), ("frame_end".to_string(), json!(z))]);
            set(&mut q, &b.extra);
            s.sub("effect.add", Value::Object(q))?;
            // the picture stays until it has faded
            if name == "fade_out" { end = z - 1.0 }
        }
        What::Wind { speed, to, from } => {
            let dir = match to.as_ref().map(|v| real(film, k, v)) {
                None => Vec3::X,
                Some(Value::Array(a)) => { let v = |i: usize| a.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32; vec3(v(0), v(1), v(2)) }
                Some(v) => {
                    // past the people of the scene, towards the thing
                    let n = v.as_str().unwrap_or_default();
                    s.doc.object(n)?;
                    let here: Vec<Vec3> = film.scenes[k].people.clone().iter().filter_map(|c| s.matrix_world(&film.rigs[c]).ok()).map(|m| m.translation.into()).collect();
                    (Vec3::from(s.matrix_world(n)?.translation) - here.iter().sum::<Vec3>() / here.len().max(1) as f32).with_z(0.0)
                }
            };
            let Some(dir) = dir.try_normalize() else { return Err(Error::invalid("the wind needs a direction: `WIND fresh to [1, 0]`")) };
            told.insert("wind".into(), json!(speed));
            told.insert("to".into(), json!((dir * if *from { -1.0 } else { 1.0 }).to_array().map(|x| (x * 1e3).round() / 1e3)));
        }
        What::Op { op } => {
            let mut q: Json = b.extra.iter().map(|(n, v)| (n.clone(), match v { Value::String(x) => film.rigs.get(x).map_or_else(|| v.clone(), |r| json!(r)), v => v.clone() })).collect();
            let takes = |n: &str| registry().get(op).map(|d| !d.schema["properties"][n].is_null());
            if op == "film.plan" { return Err(Error::invalid("a plan cannot hold itself")) }
            told.insert("op".into(), json!(op));
            let when = if takes("frame_start")? { "frame_start" } else { "frame" };
            if takes(when)? { q.entry(when).or_insert(json!(start)); }
            let v = s.sub(op, Value::Object(q))?;
            if op.starts_with("act.") { end = last(&v, start) }
        }
    }
    film.fresh = fresh && matches!(b.what, What::Music { .. } | What::Sound { .. } | What::Effect { .. } | What::Wind { .. } | What::Text { style: "lower_third", .. });
    film.before = start;
    film.t = film.t.max(end + pause);
    let first = film.scenes[k].start;
    film.scenes[k].rows.push(Row { beat: i, start: start - first, end: end - first, what: told });
    Ok(())
}
fn last(v: &Value, start: f32) -> f32 {
    v["frames"][1].as_f64().map_or(start, |x| x as f32)
}
#[allow(clippy::too_many_arguments)]
fn act(s: &mut Session, film: &mut Film, k: usize, who: &str, op: &'static str, params: &Json, extra: &Json, start: f32) -> Result<f32> {
    let fps = film.fps;
    let rig = film.rigs[who].clone();
    let mut q: Json = params.iter().map(|(n, v)| (n.clone(), if ["to", "at", "on", "prop", "path", "release"].contains(&&**n) { real(film, k, v) } else { v.clone() })).collect();
    let seconds = q.remove("seconds").and_then(|v| v.as_f64()).map(|x| x as f32);
    if op == "act.look" {
        let at = q.remove("at").unwrap_or(json!("ahead"));
        if let Some(n) = at.as_str() && !["ahead", "up", "down", "left", "right", "away", "camera"].contains(&n) && !s.doc.objects.contains_key(n) && !s.doc.collections.contains_key(n) {
            return Err(Error::not_found("object", n, s.doc.objects.keys().map(|k| &**k)));
        }
        film.looks.push(Gaze { at: start, who: who.into(), to: spot_of(&at)?, until: seconds.map(|t| start + t * fps) });
        return Ok(start + (0.45 * fps).round());
    }
    let f = ready(s, Some(&rig))?;
    let st = now(s, &f, start, Some("Body"))?;
    let word = q.get("to").and_then(|v| v.as_str()).map(String::from);
    match (op, word.as_deref()) {
        ("act.walk" | "act.run", Some("off")) => {
            // away from the nearest one, else straight ahead
            let mut d = st.front();
            let mut best = f32::MAX;
            for c in film.scenes[k].people.iter().filter(|c| *c != who) {
                let g = Figure::new(&s.doc, &film.rigs[c])?;
                let v = (st.at - now(s, &g, start, Some("Body"))?.at).with_z(0.0);
                if v.length() < best { best = v.length(); d = v.normalize_or(d) }
            }
            // not through a wall
            let stage = Stage::new(s);
            let from = st.at + Vec3::Z * f.size.leg * f.scale;
            let free = |d: Vec3| stage.hit(from, d, 7.5, &[]).unwrap_or(7.5);
            let way = [0.0f32, 0.5, -0.5, 1.0, -1.0, 1.5, -1.5].map(|a| Quat::from_rotation_z(a) * d).into_iter().fold((0.0, d), |b, d| { let x = free(d); if x > b.0 + 0.5 { (x, d) } else { b } });
            q.insert("to".into(), json!((st.at + way.1 * (way.0 - 0.5).max(1.0)).to_array()[..2]));
        }
        ("act.turn", Some(w @ ("around" | "left" | "right" | "away"))) => {
            let by = match w { "left" => 90.0, "right" => -90.0, _ => 180.0 };
            q.insert("to".into(), json!(st.yaw.to_degrees() + by));
        }
        _ => {}
    }
    let mut op = op;
    if let Some(x) = q.remove("release") { op = "act.release"; q.insert("prop".into(), x); }
    if let Some(t) = seconds { q.insert("frame_end".into(), json!(start + (t * fps).round().max(3.0))); }
    if op == "act.idle" && !q.contains_key("frame_end") { q.insert("frame_end".into(), json!(start + (2.0 * fps).round())); }
    if op == "act.idle" { q.entry("seed").or_insert(json!((start - film.scenes[k].start).round() as u64)); }
    q.insert("character".into(), json!(rig));
    q.insert("frame_start".into(), json!(start));
    q.extend(extra.clone());
    let to = ["to", "at"].iter().find_map(|x| params.get(*x)).and_then(|v| v.as_str()).filter(|n| film.rigs.contains_key(*n)).map(String::from);
    let v = s.sub(op, Value::Object(q))?;
    if let (Some(at), Some(to), Some(x)) = (v["changes_hands"].as_f64(), &to, v["prop"].as_str()) {
        // who gets something looks at it
        let at = at as f32;
        film.looks.push(Gaze { at, who: to.clone(), to: Spot::Thing(x.into()), until: Some((at + 1.5 * fps).round()) });
    }
    let end = match op {
        "act.emotion" => start + (0.4 * fps).round(),
        // the drift after it goes on under what comes next
        "act.pose" => v["there"].as_f64().map_or(last(&v, start), |t| (t as f32 + 0.2 * fps).round().min(last(&v, start))),
        _ => last(&v, start),
    };
    film.done.push(Done { start, end, who: who.into(), op, to, scene: k });
    Ok(end)
}

// ---------------------------------------------------------------- what nobody has to write

/// Who looks where: at the one who speaks, at the one spoken to; what the script says comes first.
fn faces(s: &mut Session, film: &mut Film, k: usize) -> Result<()> {
    let part = film.scenes[k].clone();
    let fps = film.fps;
    for who in &part.people {
        let rig = film.rigs[who].clone();
        let f = Figure::new(&s.doc, &rig)?;
        let mut rng = Rng::new(seed_of(who) ^ (part.end - part.start).round() as u64);
        let own: Vec<&Gaze> = film.looks.iter().filter(|g| g.who == *who && g.at >= part.start && g.at <= part.end).collect();
        let st = now(s, &f, part.start, Some("Body"))?;
        let mut nearest: Option<(f32, String)> = None;
        for o in part.people.iter().filter(|o| *o != who) {
            let g = Figure::new(&s.doc, &film.rigs[o])?;
            let v = now(s, &g, part.start, Some("Body"))?.at - st.at;
            if v.length() < 6.0 && v.normalize_or(Vec3::ZERO).dot(st.front()) > 0.2 && nearest.as_ref().is_none_or(|n| v.length() < n.0) { nearest = Some((v.length(), o.clone())) }
        }
        let person = |n: &str| Spot::Thing(film.rigs[n].clone());
        let mut list: Vec<(f32, Spot)> = vec![(part.start, nearest.as_ref().map_or(Spot::Thing("ahead".into()), |n| person(&n.1)))];
        let mut talked: Option<String> = nearest.map(|n| n.1);
        for x in film.said.iter().filter(|x| x.scene == k) {
            if x.who == *who {
                let to = x.to.clone().or(talked.clone());
                if let Some(t) = to { list.push((x.start - 2.0, person(&t))); }
            } else {
                list.push(((x.start + rng.range(0.12, 0.4) * fps).round(), person(&x.who)));
                talked = Some(x.who.clone());
            }
        }
        for g in &own {
            let until = g.until.unwrap_or(g.at + 2.2 * fps);
            list.retain(|l| l.0 < g.at - 3.0 || l.0 > until);
            list.push((g.at, g.to.clone()));
            // and back to whoever it was
            if let (Some(u), Some(b)) = (g.until, talked.as_ref()) { list.push((u.round(), person(b))) }
        }
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        list.dedup_by(|b, a| format!("{:?}", a.1) == format!("{:?}", b.1));
        for (i, (at, to)) in list.iter().enumerate() {
            let at = at.clamp(part.start, part.end - 1.0);
            let z = list.get(i + 1).map_or(part.end, |n| n.0).min(part.end);
            if z - at < 2.0 { continue }
            gaze(s, &f, to, at, z, false, 1.0, true)?;
        }
    }
    s.take_notes();
    Ok(())
}
/// Small movements for those who only stand there.
fn rest(s: &mut Session, film: &Film, k: usize) -> Result<()> {
    let part = &film.scenes[k];
    for who in &part.people {
        let rig = &film.rigs[who];
        let busy = |s: &Session, layers: &[&str]| -> Vec<(f32, f32)> { s.doc.objects[rig].animation.nla_tracks.iter().filter(|t| layers.contains(&&*t.name)).flat_map(|t| &t.strips).map(|c| (c.frame_start, c.frame_end)).filter(|c| c.1 > part.start && c.0 < part.end).collect() };
        let mut body = busy(s, &["Body"]);
        body.sort_by(|a, b| a.0.total_cmp(&b.0));
        let gaps: Vec<(f32, f32)> = body.iter().enumerate().map(|(i, c)| (c.1, body.get(i + 1).map_or(part.end, |n| n.0))).filter(|g| g.1 - g.0 > 2.4 * film.fps).collect();
        for (a, b) in gaps {
            let q = json!({ "character": rig, "frame_start": a, "frame_end": b, "strength": 0.6, "seed": (a - part.start).round() as u64 });
            let f = Figure::new(&s.doc, rig)?;
            let st = now(s, &f, a, Some("Body"))?;
            // who sits or kneels only moves when nothing else does
            if super::act::calm(&f, &st) || !busy(s, &["Arms", "Accent"]).iter().any(|c| c.1 > a && c.0 < b) { s.sub("act.idle", q)?; }
        }
    }
    s.take_notes();
    Ok(())
}
/// Cameras for a scene without SHOT lines: wide first, then whoever speaks or does something.
fn coverage(film: &Film, k: usize) -> Vec<Shown> {
    let (part, fps) = (&film.scenes[k], film.fps);
    let mut out: Vec<(f32, Value)> = vec![];
    let everybody = json!(part.people);
    enum Is<'a> { Said(&'a Spoken), Done(&'a Done) }
    let mut all: Vec<(f32, f32, Is)> = film.said.iter().filter(|x| x.scene == k).map(|x| (x.start, x.end, Is::Said(x))).chain(film.done.iter().filter(|x| x.scene == k && !["act.emotion", "act.idle"].contains(&x.op)).map(|x| (x.start, x.end, Is::Done(x)))).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.push((part.start, json!({ "subject": everybody, "size": "wide", "move": "push_in", "amount": 0.4 })));
    let mut n = 0;
    let shortest = 1.1 * fps;
    for (i, (a, b, what)) in all.iter().enumerate() {
        let v = match what {
            Is::Said(x) => {
                let other = x.to.clone().or_else(|| part.people.iter().find(|p| **p != x.who).cloned());
                n += 1;
                let mut v = match (n % 6, x.strong, &other) {
                    (_, true, _) => json!({ "subject": x.who, "size": "close_up" }),
                    (1 | 2, _, Some(o)) => json!({ "subject": x.who, "size": "medium_close", "angle": "over_shoulder", "with": o }),
                    (5, _, Some(o)) => json!({ "subject": [x.who, o], "size": "medium" }),
                    (0, ..) => json!({ "subject": x.who, "size": "close_up" }),
                    _ => json!({ "subject": x.who, "size": "medium_close" }),
                };
                if let Some(o) = other { v["with"] = json!(o); }
                if v["subject"].is_array() { v.as_object_mut().unwrap().remove("with"); }
                if b - a > 3.5 * fps && v.get("angle").is_none() { v["move"] = json!("push_in"); v["amount"] = json!(0.6) }
                v
            }
            Is::Done(x) => match (x.op, &x.to) {
                ("act.give" | "act.reach", Some(t)) => json!({ "subject": [x.who, t], "size": "medium" }),
                ("act.walk" | "act.run", _) => json!({ "subject": x.who, "size": if b - a > 2.5 * fps { "wide" } else { "medium_wide" } }),
                ("act.sit" | "act.stand" | "act.jump", _) => json!({ "subject": x.who, "size": "medium_wide" }),
                _ => json!({ "subject": x.who, "size": "medium" }),
            },
        };
        // the first moment belongs to the wide one
        let mut at = (a - if matches!(what, Is::Said(_)) { 0.2 * fps } else { 0.05 * fps }).round();
        if i == 0 { at = at.max(part.start + 1.6 * fps).min(b - shortest).max(part.start + shortest) }
        let (when, same) = out.last().map(|l| (l.0, l.1 == v)).unwrap();
        if same || part.end - at < shortest { continue }
        if at - when < shortest { if i == 0 || out.len() == 1 { continue } out.pop(); if out.last().is_some_and(|l| l.1 == v) { continue } out.push((when, v)); continue }
        out.push((at, v));
    }
    out.into_iter().map(|(start, v)| Shown { start, scene: k, params: v.as_object().cloned().unwrap_or_default(), beat: None }).collect()
}
/// The shots of a scene with their times.
fn list_cuts(film: &mut Film, k: usize, script: &Script) {
    let part = film.scenes[k].clone();
    let mut list: Vec<(f32, Json, Option<usize>)> = film.shots.iter().filter(|x| x.scene == k).map(|x| (x.start, x.params.clone(), x.beat)).collect();
    list.iter_mut().for_each(|l| l.0 = part.start + ((l.0 - part.start) / film.every).round() * film.every);
    list.sort_by(|a, b| a.0.total_cmp(&b.0));
    if let Some(l) = list.first_mut() {
        // a scene begins with its first shot
        if l.0 > part.start && l.0 - part.start < 1.2 * film.fps { l.0 = part.start }
        if l.0 > part.start { let v = json!({ "subject": part.people, "size": "wide" }); list.insert(0, (part.start, v.as_object().cloned().unwrap(), None)) }
    }
    let mut out: Vec<Cut> = vec![];
    for i in 0..list.len() {
        let (a, mut q, beat) = list[i].clone();
        let b = list.get(i + 1).map_or(part.end, |n| n.0 - 1.0);
        if b - a < 2.0 {
            if let Some(x) = beat.map(|b| &script.beats[b]) { film.notes.insert(format!("line {}: `{}` has no time: nothing happens before the next shot; put a WAIT behind it", x.line, short(&x.text))); }
            continue;
        }
        if !q.contains_key("subject") {
            let wide = matches!(q.get("size").and_then(|v| v.as_str()), Some("wide" | "extreme_wide" | "medium_wide"));
            let next = film.said.iter().map(|x| (x.start, x.end, &x.who, x.scene)).chain(film.done.iter().map(|x| (x.start, x.end, &x.who, x.scene))).filter(|x| x.3 == k && x.1 > a).min_by(|a, b| a.0.total_cmp(&b.0));
            q.insert("subject".into(), match next { Some(n) if !wide => json!(n.2), _ => json!(part.people) });
        }
        out.push(Cut { beat, start: a - part.start, end: b - part.start, what: q });
    }
    film.scenes[k].shots = out;
}
/// A shot in a few words.
fn words(q: &Json) -> String {
    let mut w: Vec<String> = ["subject", "size", "to_size", "angle", "with", "side", "move", "box"].iter().filter_map(|k| q.get(*k)).map(|v| match v { Value::String(s) => s.clone(), v => v.to_string().replace(['"', '[', ']'], "").replace(',', "+") }).collect();
    w.dedup();
    w.join(", ")
}
fn cameras(s: &mut Session, film: &mut Film, k: usize, script: &Script) -> Result<()> {
    let first = film.scenes[k].start;
    let mut cuts = std::mem::take(&mut film.scenes[k].shots);
    s.doc.scene_mut().props.insert(NOW.into(), json!([first, film.scenes[k].end]));
    for c in &mut cuts {
        let mut q = c.what.clone();
        for key in ["subject", "with"] { if let Some(v) = q.get(key) { let r = real(film, k, v); q.insert(key.into(), r); } }
        q.insert("frame_start".into(), json!(first + c.start));
        q.insert("frame_end".into(), json!(first + c.end));
        let from = c.beat.map(|b| &script.beats[b]);
        match s.sub("shot.add", Value::Object(q)) {
            Ok(v) => for (to, from) in [("hidden", "hidden"), ("in_frame", "in_frame"), ("subject_at", "box"), ("speaker_face", "speaker_face"), ("speakers", "speakers")] { if let Some(x) = v.get(from) { c.what.insert(to.into(), x.clone()); } },
            Err(e) => film.wrong.push(from.map_or_else(|| Mistake { line: 0, text: format!("scene {}, a camera chosen for you", k + 1), error: e.to_string() }, |b| Mistake { line: b.line, text: b.text.clone(), error: e.to_string() })),
        }
        remarks(s, film, from.map(|b| b.line));
    }
    s.doc.scene_mut().props.shift_remove(NOW);
    film.scenes[k].shots = cuts;
    lips(film, k);
    Ok(())
}
/// How much of every line is seen on the lips, over all shots that show it.
fn lips(film: &mut Film, k: usize) {
    let part = &mut film.scenes[k];
    for r in part.rows.iter_mut().filter(|r| r.what.contains_key("says")) {
        let Some(rig) = r.what["who"].as_str().and_then(|w| film.rigs.get(w)) else { continue };
        let (mut all, mut seen, mut why) = (0.0, 0.0, None);
        for c in &part.shots {
            let Some(v) = c.what.get("speakers").and_then(|v| v.get(rig)) else { continue };
            let long = (r.end.min(c.end) - r.start.max(c.start)).max(0.0) as f64;
            all += long;
            seen += long * v["seen"].as_f64().unwrap_or(1.0);
            if long > 0.0 && v["seen"].as_f64() < Some(0.5) { why = v["why"].as_str().map(String::from) }
        }
        if all < 1.0 { continue }
        r.what.insert("face_seen".into(), json!(num((seen / all) as f32)));
        if let Some(w) = why { r.what.insert("unseen_because".into(), json!(w)); }
    }
}
/// Lines whose speaker is not seen speaking.
fn unseen(film: &Film, scripts: &[Script]) -> Vec<String> {
    film.scenes.iter().zip(scripts).flat_map(|(p, t)| p.rows.iter().map(move |r| (r, &t.beats[r.beat]))).filter(|(r, _)| r.what.get("face_seen").and_then(|v| v.as_f64()).is_some_and(|x| x < 0.5)).map(|(r, b)| {
        let who = r.what["who"].as_str().unwrap_or_default();
        let (is, then) = match r.what.get("unseen_because").and_then(|w| w.as_str()) {
            Some("turned away") => ("is turned away", format!("leave out the side in the SHOT, or let {who} turn before the line")),
            Some("covered") => ("is covered", "take another side or a nearer size".into()),
            _ => ("is not in the picture", format!("put `SHOT close up of {who}` before the line, or write `{who} (off): ...` if that is meant")),
        };
        format!("line {}: nobody sees {who} say this: the mouth {is}; {then}", b.line)
    }).collect()
}
fn music(s: &mut Session, film: &Film, end: f32, volume: f32) -> Result<()> {
    let list: Vec<(f32, &Option<String>, &Json)> = film.scenes.iter().flat_map(|p| p.music.iter().map(|m| (p.start + m.0, &m.1, &m.2))).collect();
    let fps = film.fps;
    for (i, (a, what, extra)) in list.iter().enumerate() {
        let Some(w) = what else { continue };
        if w.contains('.') && !s.doc.sounds.contains_key(w) && !s.doc.resolve_path(w).exists() { s.note(format!("the music file {w} is not there yet")); continue }
        let b = list.get(i + 1).map_or(end, |n| n.0);
        if b - a < fps { continue }
        let mut q = Map::from_iter([("frame".to_string(), json!(a)), ("frame_end".to_string(), json!(b)), ("volume".to_string(), json!(volume)), ("duck".to_string(), json!(true)), ("fade_out".to_string(), json!((1.5 * fps).min((b - a) / 2.0).round()))]);
        let file = w.contains('.');
        q.insert(if file { "path" } else { "mood" }.into(), json!(w));
        if file { q.insert("repeat".into(), json!(true)); }
        q.extend((*extra).clone());
        s.sub(if file { "sound.add" } else { "sound.music" }, Value::Object(q)).map_err(|e| Error::invalid(format!("music {w}: {e}")))?;
    }
    s.take_notes();
    Ok(())
}
/// One wind for the whole film, that turns and changes with the scenes.
fn winds(s: &mut Session, film: &Film) -> Result<()> {
    const NAME: &str = "Film Wind";
    if s.doc.objects.contains_key(NAME) { s.sub("object.delete", json!({ "objects": NAME }))?; }
    // frame, speed, direction, at once
    let mut list: Vec<(f32, f32, Vec3, bool)> = vec![];
    for p in &film.scenes {
        let rows = p.rows.iter().filter_map(|r| Some((r, r.what.get("wind")?.as_f64()? as f32, serde_json::from_value::<[f32; 3]>(r.what.get("to")?.clone()).ok()?)));
        let mut first = true;
        for (r, v, d) in rows {
            let at = p.start + r.start;
            if first && r.start > 0.5 && list.last().is_some_and(|l| l.1 > 0.0) { let d = list.last().unwrap().2; list.push((p.start, 0.0, d, true)) }
            list.push((at, v, d.into(), r.start < 0.5));
            first = false;
        }
        if first && let Some(l) = list.last().copied().filter(|l| l.1 > 0.0) { list.push((p.start, 0.0, l.2, true)) }
    }
    if list.iter().all(|l| l.1 == 0.0) { return Ok(()) }
    s.sub("force.add", json!({ "type": "wind", "strength": 1.0, "direction": list[0].2.to_array(), "location": [0, 0, 3], "name": NAME }))?;
    let mut was = 0.0;
    s.doc.key(Kind::Object, NAME, "force_field.strength", 1.0, &[if list[0].3 && list[0].0 <= 1.0 { list[0].1 } else { 0.0 }], Interpolation::Linear)?;
    for (at, v, d, cut) in list {
        let turn = quat_to_euler(Quat::from_rotation_arc(Vec3::Z, d.normalize()), RotationMode::Xyz);
        s.doc.key(Kind::Object, NAME, "rotation_euler", at, &turn.to_array(), Interpolation::Constant)?;
        for (f, x) in if cut { [(at - 1.0, was), (at, v)] } else { [(at, was), (at + (0.6 * film.fps).round(), v)] } {
            if f >= 1.0 { s.doc.key(Kind::Object, NAME, "force_field.strength", f, &[x], Interpolation::Linear)?; }
        }
        was = v;
    }
    s.take_notes();
    Ok(())
}
/// Everything shows in its own scenes only, by keys.
fn visible(s: &mut Session, film: &Film, places: &IndexMap<String, Vec<String>>, start: &IndexMap<String, std::sync::Arc<Object>>) -> Result<()> {
    let n = film.scenes.len();
    let mut rows: IndexMap<String, Vec<bool>> = IndexMap::new();
    for k in 0..n {
        dress(s, film, k, places, start);
        for name in places.values().flatten().cloned().chain(film.rigs.values().flat_map(|r| s.doc.with_descendants(r))) {
            if let Some(o) = s.doc.objects.get(&name) { rows.entry(name).or_insert_with(|| vec![false; n])[k] = !o.hide_render }
        }
    }
    for (name, row) in rows {
        let was = start.get(&name).map_or((false, false), |o| (o.hide_viewport, o.hide_render));
        { let o = s.doc.object_mut(&name)?; (o.hide_viewport, o.hide_render) = was }
        if was.1 || row.iter().all(|x| *x) { continue }
        let mut last = None;
        for (k, show) in row.iter().enumerate() {
            if last == Some(*show) { continue }
            last = Some(*show);
            for p in ["hide_viewport", "hide_render"] { s.doc.key(Kind::Object, &name, p, film.scenes[k].start, &[if *show { 0.0 } else { 1.0 }], Interpolation::Constant)?; }
        }
    }
    // the sky of each place
    let record = |p: &str| s.doc.worlds.keys().find(|w| **w == format!("World {p}")).cloned();
    let cuts: Vec<WorldCut> = film.scenes.iter().filter_map(|p| Some(WorldCut { frame: p.start, world: record(p.place.as_ref()?)? })).collect();
    if let Some(c) = cuts.first() { s.doc.scene_mut().world = Some(c.world.clone()) }
    s.doc.scene_mut().world_cuts = if cuts.len() > 1 { cuts } else { vec![] };
    Ok(())
}

pub(crate) fn register(r: &mut Registry) {
    r.op("film.plan", plan_op);
    r.op("film.check", check_op).read_only();
    r.op("film.draft", draft_op).read_only();
}
