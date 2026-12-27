//! The story as a project: begin, change, look at, check.

use super::{data::*, manga::unread, voice};
use crate::*;
use genga_anime::shot::{Known, What, read_script};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// Begin a story that becomes a film: from what the user told and the pictures that came with it. It is kept in the document and, readable, as story.json and script.txt in its own folder. A document that has never been saved is saved there too. Look at every picture of the user first and write down what it shows. For a manga manga.open begins the story.
///
/// Then story.set fills in cast, places and scenes; story.check tells what is still open.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewStory {
    title: String,
    /// the story in the user's words, whole
    text: Option<String>,
    /// what is spoken in the film: "en" (default), "ja", "hi" ...
    language: Option<String>,
    /// [width, height]; default [1280, 720]. [720, 1280] is for phones
    size: Option<[u32; 2]>,
    /// default 24
    fps: Option<f32>,
    /// how long the film should be
    seconds: Option<f32>,
    /// pictures of the user and what each shows: {"mira.png": "Mira, the main character", "station.jpg": "the platform"}; a list works too
    pictures: Option<Pictures>,
    /// make the whole film without showing the plan first; default false
    #[serde(default)]
    auto: bool,
    /// replace the story that is there
    #[serde(default)]
    again: bool,
}
#[derive(Deserialize, JsonSchema)]
#[serde(untagged, expecting = "expected pictures as {\"mira.png\": \"what it shows\"} or as a list of files")]
enum Pictures { Said(#[schemars(with = "std::collections::BTreeMap<String, String>")] IndexMap<String, String>), Files(Vec<String>) }
impl Pictures {
    fn put(self, s: &Session, t: &mut Story) -> Result<()> {
        let v: Vec<(String, String)> = match self { Pictures::Said(m) => m.into_iter().collect(), Pictures::Files(v) => v.into_iter().map(|f| (f, String::new())).collect() };
        for (f, what) in v { t.pictures.insert(picture(s, &f)?, what); }
        Ok(())
    }
}
/// A picture that is there and can be read.
fn picture(s: &Session, f: &str) -> Result<String> {
    let k = kept(s, f)?;
    image::image_dimensions(s.doc.resolve_path(&k)).map_err(|e| Error::invalid(format!("{f} cannot be read as a picture: {e}")))?;
    Ok(k)
}
fn new(s: &mut Session, p: NewStory) -> Result<Value> {
    if find(s)?.is_some() && !p.again { return Err(Error::invalid("there is a story in this document already: story.set changes it; \"again\": true replaces it, or begin a new document with file.new")) }
    if p.title.trim().is_empty() { return Err(Error::invalid("the story needs a title")) }
    // before the document gets a folder of its own
    let mut t = Story::default();
    if let Some(x) = p.pictures { x.put(s, &mut t)? }
    let title = p.title.trim().to_string();
    let folder = house(s, &title)?;
    t = Story { title, folder, text: p.text.unwrap_or_default(), seconds: p.seconds, auto: p.auto, ..t };
    general(&mut t, p.language, p.size, p.fps)?;
    put(s, &t)?;
    Ok(json!({ "story": t.title, "folder": s.doc.resolve_path(&t.folder), "pictures": t.pictures, "next": "story.set {\"cast\": {...}, \"places\": {...}, \"scenes\": {...}}; character.like and place.like build people and places after a picture; story.check tells what is open" }))
}
fn general(t: &mut Story, language: Option<String>, size: Option<[u32; 2]>, fps: Option<f32>) -> Result<()> {
    if let Some(l) = language { t.language = l.trim().to_lowercase() }
    if let Some(z) = size {
        if z.iter().any(|v| !(64..=4096).contains(v)) { return Err(Error::invalid(format!("a film of {}x{} cannot be made; 1280x720 is usual, each side 64 to 4096", z[0], z[1]))) }
        t.size = z.map(|v| v / 2 * 2);
    }
    if let Some(f) = fps {
        if !(6.0..=60.0).contains(&f) { return Err(Error::invalid(format!("fps must be 6 to 60, not {f}; films have 24"))) }
        t.fps = f;
    }
    Ok(())
}

/// Change any part of the story; what is not named stays. Entries of cast, places and scenes are merged by name, `null` takes one away.
///
/// `{"cast": {"Mira": {"role": "looks for her brother", "preset": "sailor_girl", "pictures": ["mira.png"], "voice": {"like": "a girl of 16, bright, a little hoarse"}}}, "places": {"Station": {"pictures": ["station.png"], "build": [{"op": "object.add", ...}], "marks": {"stairs": [6, 0.5]}}}, "scenes": {"Arrival": {"place": "Station", "script": ["Mira at [-3, 0] facing Ken", "SHOT wide of Mira and Ken", "Mira (worried, to Ken): There you are!"]}}}`
/// Scripts are written as in the guide "script". Instead of `scenes`, `script` takes the whole text with its SCENE lines.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetStory {
    title: Option<String>,
    text: Option<String>,
    language: Option<String>,
    size: Option<[u32; 2]>,
    fps: Option<f32>,
    seconds: Option<f32>,
    auto: Option<bool>,
    pictures: Option<Pictures>,
    /// name -> what character.create takes or {"file": "ken.vrm"}, and role, pictures (what the person looks like), voice (see voice.cast)
    #[schemars(with = "Option<std::collections::BTreeMap<String, Option<serde_json::Map<String, Value>>>>")]
    cast: Option<IndexMap<String, Option<Json>>>,
    /// name -> build (operators), marks, as in film.plan, and pictures, time, notes
    #[schemars(with = "Option<std::collections::BTreeMap<String, Option<serde_json::Map<String, Value>>>>")]
    places: Option<IndexMap<String, Option<Json>>>,
    /// name -> {place, script}; new ones come at the end
    #[schemars(with = "Option<std::collections::BTreeMap<String, Option<SetScene>>>")]
    scenes: Option<IndexMap<String, Option<SetScene>>>,
    /// all scenes in one text
    #[schemars(with = "Option<String>")]
    script: Option<Value>,
    /// names of all scenes in their order
    order: Option<Vec<String>>,
    /// operators for the whole film, after cast and places
    setup: Option<Vec<Value>>,
    /// more for film.plan: {"music_volume": 0.3, "subtitles": false, "engine": "TOON", "figures_every": 3}
    film: Option<Json>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetScene {
    place: Option<String>,
    /// lines of a film script
    #[schemars(with = "Option<Vec<String>>")]
    script: Option<Value>,
    /// put it before this scene
    before: Option<String>,
}
/// What a member of the cast has besides its look.
const MINE: [&str; 5] = ["role", "pictures", "voice", "colors", "notes"];
/// What a place has besides what film.plan takes.
const PLACE: [&str; 6] = ["pictures", "time", "palette", "notes", "how", "colors"];
const FILM: [&str; 4] = ["music_volume", "subtitles", "engine", "figures_every"];

fn lines(v: Value) -> Result<Vec<String>> {
    let v: Vec<String> = match v {
        Value::String(t) => t.lines().map(String::from).collect(),
        Value::Array(a) => a.into_iter().map(|x| match x { Value::String(t) => Ok(t), Value::Object(o) => Ok(Value::Object(o).to_string()), x => Err(Error::invalid(format!("a line of the script is a text or an operator, not {x}"))) }).collect::<Result<_>>()?,
        _ => return Err(Error::invalid("a script is a list of lines or one text")),
    };
    Ok(v.into_iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
}
fn merge(into: &mut Json, with: Json) {
    for (k, v) in with { if v.is_null() { into.remove(&k); } else { into.insert(k, v); } }
}
fn set(s: &mut Session, p: SetStory) -> Result<Value> {
    let mut t = get(s)?;
    general(&mut t, p.language, p.size, p.fps)?;
    if let Some(x) = p.title { t.title = x }
    if let Some(x) = p.text { t.text = x }
    if let Some(x) = p.auto { t.auto = x }
    if p.seconds.is_some() { t.seconds = p.seconds }
    if let Some(x) = p.setup { t.setup = x }
    if let Some(x) = p.film {
        if let Some(k) = x.keys().find(|k| !FILM.contains(&&***k)) { return Err(Error::not_found("parameter of the film", k, FILM)) }
        merge(&mut t.film, x);
    }
    if let Some(x) = p.pictures { x.put(s, &mut t)? }
    let files = |s: &Session, m: &mut Json| -> Result<()> {
        let Some(v) = m.get("pictures").cloned().filter(|v| !v.is_null()) else { return Ok(()) };
        let v: Names = serde_json::from_value(v).map_err(|_| Error::invalid("`pictures` is a file or a list of files"))?;
        // "p1.2" is a panel
        let v = v.list().iter().map(|f| if t.pages.is_empty() || t.panel(f).is_err() || f.contains('/') || f.contains(".p") { picture(s, f) } else { Ok(f.clone()) }).collect::<Result<Vec<_>>>()?;
        m.insert("pictures".into(), json!(v));
        Ok(())
    };
    let (mut cast, mut places) = (t.cast.clone(), t.places.clone());
    for (n, x) in p.cast.into_iter().flatten() {
        let key = cast.keys().find(|k| k.eq_ignore_ascii_case(&n)).cloned();
        let Some(mut x) = x else { cast.shift_remove(&key.ok_or_else(|| Error::not_found("member of the cast", &n, t.cast.keys().map(|k| &**k)))?); continue };
        if ["narrator", "scene", "shot", "wait", "title", "caption", "music", "sound", "effect", "fade"].contains(&&*n.to_lowercase()) && !n.eq_ignore_ascii_case("narrator") { return Err(Error::invalid(format!("\"{n}\" cannot be a name: in a script that word begins a line of its own"))) }
        let known = &registry().get("character.create")?.schema["properties"];
        if let Some(k) = x.keys().find(|k| !MINE.contains(&&***k) && !["file", "object", "step"].contains(&&***k) && known.get(&***k).is_none()) {
            return Err(Error::invalid(format!("{n}: {}", Error::not_found("word", k, MINE.iter().copied().chain(["file", "object", "step"]).chain(known.as_object().into_iter().flatten().map(|x| &**x.0))))));
        }
        files(s, &mut x).map_err(|e| Error::invalid(format!("{n}: {e}")))?;
        if let Some(v) = x.get("voice").filter(|v| !v.is_null()) { let v = voice::given(s, v).map_err(|e| Error::invalid(format!("{n}: {e}")))?; x.insert("voice".into(), v); }
        merge(cast.entry(key.unwrap_or(n)).or_default(), x);
    }
    for (n, x) in p.places.into_iter().flatten() {
        let key = places.keys().find(|k| k.eq_ignore_ascii_case(&n)).cloned();
        let Some(mut x) = x else { places.shift_remove(&key.ok_or_else(|| Error::not_found("place", &n, t.places.keys().map(|k| &**k)))?); continue };
        if let Some(k) = x.keys().find(|k| !PLACE.contains(&&***k) && !["build", "marks", "objects"].contains(&&***k)) { return Err(Error::invalid(format!("{n}: {}", Error::not_found("word", k, ["build", "marks", "objects"].into_iter().chain(PLACE))))) }
        files(s, &mut x).map_err(|e| Error::invalid(format!("{n}: {e}")))?;
        merge(places.entry(key.unwrap_or(n)).or_default(), x);
    }
    (t.cast, t.places) = (cast, places);
    let mut touched: Vec<String> = vec![];
    if let Some(x) = p.script {
        let v = scenes_of(&lines(x)?.join("\n"));
        touched.extend(v.iter().map(|x| x.name.clone()));
        t.scenes = v;
    }
    for (n, x) in p.scenes.into_iter().flatten() {
        let at = t.scenes.iter().position(|y| y.name.eq_ignore_ascii_case(&n));
        let Some(x) = x else { t.scenes.remove(at.ok_or_else(|| Error::not_found("scene", &n, t.scenes.iter().map(|x| &*x.name)))?); continue };
        let mut y = at.map_or(SceneText { name: n.clone(), ..Default::default() }, |i| t.scenes[i].clone());
        if let Some(p) = x.place { y.place = t.places.keys().find(|k| k.eq_ignore_ascii_case(&p)).cloned().unwrap_or(p) }
        if let Some(v) = x.script {
            let mut v = lines(v)?;
            // a SCENE line that came along says the place
            if let Some(l) = v.first().filter(|l| l.to_lowercase().starts_with("scene ")) { let q = scenes_of(l); if y.place.is_empty() { y.place = q[0].place.clone() } v.remove(0); }
            if let Some(l) = v.iter().find(|l| l.to_lowercase().starts_with("scene ")) { return Err(Error::invalid(format!("scene \"{n}\" holds another scene (`{l}`): give each its own name, or pass the whole text as `script`"))) }
            y.script = v;
        }
        touched.push(y.name.clone());
        match at { Some(i) => t.scenes[i] = y, None => t.scenes.push(y) }
        if let Some(b) = x.before {
            let from = t.scenes.iter().position(|y| y.name.eq_ignore_ascii_case(&n)).unwrap();
            let y = t.scenes.remove(from);
            let to = t.scenes.iter().position(|y| y.name.eq_ignore_ascii_case(&b)).ok_or_else(|| Error::not_found("scene", &b, t.scenes.iter().map(|x| &*x.name)))?;
            t.scenes.insert(to, y);
        }
    }
    if let Some(o) = p.order {
        let mut v = vec![];
        for n in &o { let i = t.scenes.iter().position(|y| y.name.eq_ignore_ascii_case(n)).ok_or_else(|| Error::not_found("scene", n, t.scenes.iter().map(|x| &*x.name)))?; v.push(t.scenes.remove(i)) }
        if !t.scenes.is_empty() { return Err(Error::invalid(format!("`order` names every scene once; missing: {}", t.scenes.iter().map(|x| &*x.name).collect::<Vec<_>>().join(", ")))) }
        t.scenes = v;
    }
    // a feeling nobody can show is wrong today and tomorrow; a name may still get its person
    for m in mistakes(&t).iter().filter(|m| touched.contains(&m.0)) {
        if m.2.contains("feeling \"") { return Err(Error::invalid(format!("scene \"{}\", `{}`: {}", m.0, m.1, m.2))) }
        s.note(format!("scene \"{}\", `{}`: {}", m.0, m.1, m.2));
    }
    put(s, &t)?;
    Ok(brief(&t))
}
/// Lines that film.plan will not understand: scene, line, why.
fn mistakes(t: &Story) -> Vec<(String, String, String)> {
    let (cast, places): (Vec<String>, Vec<String>) = (t.cast.keys().cloned().collect(), t.places.keys().cloned().collect());
    let known = Known { cast: &cast, places: &places };
    t.scenes.iter().flat_map(|x| read_script(&x.script.join("\n"), &known).1.into_iter().map(|m| (x.name.clone(), m.text, m.error))).collect()
}
fn brief(t: &Story) -> Value {
    json!({
        "story": t.title, "cast": t.cast.keys().collect::<Vec<_>>(), "places": t.places.keys().collect::<Vec<_>>(),
        "scenes": t.scenes.iter().map(|x| format!("{}: {}, {} lines", x.name, if x.place.is_empty() { "no place" } else { &x.place }, x.script.len())).collect::<Vec<_>>(),
        "next": "story.check tells what is still open",
    })
}

/// The story as it is: cast, places, scenes; with `scene` the script of one scene, with `panels` also what was read in the panels of a manga.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Info {
    /// only this scene, with its script
    scene: Option<String>,
    /// also what was read in the panels
    #[serde(default)]
    panels: bool,
}
fn info(s: &mut Session, p: Info) -> Result<Value> {
    let t = get(s)?;
    if let Some(n) = p.scene {
        let x = t.scenes.iter().find(|x| x.name.eq_ignore_ascii_case(&n)).ok_or_else(|| Error::not_found("scene", &n, t.scenes.iter().map(|x| &*x.name)))?;
        return Ok(json!(x));
    }
    let mut v = serde_json::to_value(&t).map_err(|e| Error::other(e.to_string()))?;
    let m = v.as_object_mut().unwrap();
    m.insert("folder".into(), json!(s.doc.resolve_path(&t.folder)));
    if !t.pages.is_empty() {
        m.insert("pages".into(), json!(t.pages.iter().enumerate().map(|(i, l)| format!("page {}: {} panels, {} read", i + 1, l.panels.len(), l.panels.iter().filter(|d| d.read.is_some()).count())).collect::<Vec<_>>()));
        if p.panels { m.insert("panels".into(), json!(t.pages.iter().enumerate().flat_map(|(i, l)| l.panels.iter().enumerate().filter_map(move |(k, d)| Some((id(i, k), json!(d.read.as_ref()?))))).collect::<Json>())); }
    }
    Ok(v)
}

/// What film.plan gets.
pub fn plan(t: &Story, s: &Session) -> Json {
    // the narrator has a voice, but no body
    let cast: Json = t.cast.iter().filter(|(n, _)| !n.eq_ignore_ascii_case("narrator")).map(|(n, c)| (n.clone(), Value::Object(c.iter().filter(|(k, _)| !MINE.contains(&&***k)).map(|(k, v)| (k.clone(), v.clone())).collect()))).collect();
    let places: Json = t.places.iter().map(|(n, c)| (n.clone(), Value::Object(c.iter().filter(|(k, _)| !PLACE.contains(&&***k)).map(|(k, v)| (k.clone(), v.clone())).collect()))).collect();
    let mut p = t.film.clone();
    p.insert("script".into(), json!(voice::with_sound(t, s)));
    p.insert("cast".into(), Value::Object(cast));
    p.insert("places".into(), Value::Object(places));
    p.insert("setup".into(), json!(t.setup));
    p.insert("fps".into(), json!(t.fps));
    p.insert("size".into(), json!(t.size));
    p
}
/// Words without marks and spaces: is it the same sentence?
fn plain(t: &str) -> String {
    t.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}
/// Which line of the whole script belongs to which scene.
fn scene_at(t: &Story, line: usize) -> Option<(&SceneText, Option<&String>)> {
    let mut n = 1;
    for x in &t.scenes {
        if line < n + x.script.len() + 2 { return Some((x, line.checked_sub(n + 1).and_then(|i| x.script.get(i)))) }
        n += x.script.len() + 2;
    }
    None
}

/// Is the story ready to become a film? One list of what is still open, the most important first, each with what to do: people who speak but are not in the cast, places that are not built, lines nobody can follow, panels of a manga that are not used, words that differ from the printed ones, lines without a voice, faces that cannot be seen speaking. And how long the film will be, scene by scene. Changes nothing.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CheckStory {}
fn check(s: &mut Session, _: CheckStory) -> Result<Value> {
    let t = get(s)?;
    // must: no film without it; should: the film is wrong or poor; could: better with it
    let mut open: Vec<(u8, String, String)> = vec![];
    let mut add = |n: u8, what: String, fix: &str| open.push((n, what, fix.into()));
    let left = unread(&t);
    if !left.is_empty() { add(0, format!("{} panels are not read yet: {}", left.len(), list(&left)), "manga.panel shows them, manga.read keeps what is in them; {\"skip\": \"why\"} leaves one out") }
    if t.scenes.is_empty() { add(0, "there are no scenes".into(), if t.pages.is_empty() { "story.set {\"scenes\": {\"Arrival\": {\"place\": \"Station\", \"script\": [...]}}}" } else { "manga.script makes them out of the panels" }) }
    if t.cast.is_empty() && !t.scenes.is_empty() { add(0, "there is nobody in the cast".into(), "story.set {\"cast\": {\"Mira\": {\"preset\": \"sailor_girl\"}}}, or character.like after a picture") }
    for (n, c) in &t.cast { if c.keys().all(|k| MINE.contains(&&**k)) && !n.eq_ignore_ascii_case("narrator") { add(0, format!("{n} has no look yet"), "character.like {\"name\": ..., \"image\": ...} after a picture, or story.set with what character.create takes") } }
    for x in &t.scenes {
        if x.script.is_empty() { add(0, format!("scene \"{}\" is empty", x.name), "story.set {\"scenes\": {name: {\"script\": [...]}}}") }
        if x.place.is_empty() { add(1, format!("scene \"{}\" has no place", x.name), "story.set {\"scenes\": {name: {\"place\": ...}}}") }
        else if !t.places.keys().any(|k| k.eq_ignore_ascii_case(&x.place)) { add(0, format!("the place \"{}\" of scene \"{}\" does not exist", x.place, x.name), "story.set {\"places\": {name: {\"build\": [...]}}}, or place.like after a picture") }
    }
    for (n, c) in &t.places { if c.get("build").and_then(|b| b.as_array()).is_none_or(|b| b.is_empty()) && c.get("objects").is_none() { add(1, format!("the place \"{n}\" is not built yet"), "place.like {\"name\": ..., \"image\": ...} after a picture, or story.set with \"build\"") } }
    let mut wrong = mistakes(&t);
    wrong.retain(|m| !m.2.contains("no place") || t.places.is_empty());
    for (x, l, e) in &wrong { add(0, format!("scene \"{x}\", `{}`: {e}", genga_anime::shot::short(l)), "story.set corrects the scene") }
    panels(&t, &mut add);
    // the film itself, without making it
    let mut out = json!({});
    if !open.iter().any(|x| x.0 == 0) {
        let q = plan(&t, s);
        let r = s.sub("film.check", Value::Object(q))?;
        let notes = s.take_notes();
        let mut add = |n: u8, what: String, fix: &str| open.push((n, what, fix.into()));
        for e in r["errors"].as_array().into_iter().flatten() {
            let at = e["line"].as_u64().and_then(|l| scene_at(&t, l as usize)).map_or(String::new(), |x| format!("scene \"{}\", ", x.0.name));
            add(0, format!("{at}`{}`: {}", e["text"].as_str().or(e["in"].as_str()).unwrap_or(""), e["error"].as_str().unwrap_or("")), "story.set corrects it");
        }
        if r["ok"] == true {
            let seconds = r["seconds"].as_f64().unwrap_or(0.0) as f32;
            out["seconds"] = r["seconds"].clone();
            if let Some(want) = t.seconds && (seconds < 0.7 * want || seconds > 1.35 * want) { add(1, format!("the film becomes {seconds:.0} s long, {want:.0} s were asked for"), if seconds < want { "more shots and pauses (WAIT), or more scenes" } else { "shorter lines, fewer shots" }) }
            let scenes = r["scenes"].as_array().cloned().unwrap_or_default();
            out["scenes"] = json!(scenes.iter().map(|x| json!({ "scene": x["ref"], "place": x["place"], "seconds": x["seconds"], "shots": x["shots"].as_array().map_or(0, |v| v.len()), "lines": x["lines"].as_array().map_or(0, |v| v.iter().filter(|l| !l["says"].is_null()).count()) })).collect::<Vec<_>>());
            for x in &scenes { for q in x["shots"].as_array().into_iter().flatten() {
                let long = q["seconds"].as_f64().unwrap_or(0.0);
                if long > 12.0 { add(2, format!("a shot in scene {} lasts {long:.0} s: {}", x["ref"], q["line"].as_u64().and_then(|l| scene_at(&t, l as usize)?.1).map_or("", |l| l)), "cut to the listener or closer in between: a shot is 2 to 5 seconds") }
            } }
            // a lamp of an asset gives way to the light of the place: that is wanted
            for n in notes.iter().filter(|n| !n.starts_with("replaced the lights") && !n.contains("a wider lens")).take(12) {
                let n = lines_named(&t, n);
                add(if ["not seen", "nobody sees", "face", "stands before", "out of the picture"].iter().any(|k| n.contains(k)) { 1 } else { 2 }, n, "story.set changes the lines")
            }
            let mute: Vec<usize> = r["lines_without_sound"].as_array().into_iter().flatten().filter_map(|l| Some(l.as_u64()? as usize)).collect();
            let missing: Vec<&str> = r["missing_files"].as_array().into_iter().flatten().filter_map(|f| f.as_str()).collect();
            if !missing.is_empty() { add(1, format!("files are named but not there: {}", missing.join(", ")), "put them there, or take the name out of the line") }
            voice::open(s, &t, mute.len(), &mut add);
        }
    }
    open.sort_by_key(|x| x.0);
    let must = open.iter().filter(|x| x.0 == 0).count();
    let mut v = json!({ "ready": must == 0, "open": open.iter().map(|(n, what, fix)| json!({ "need": (["must", "should", "could"][*n as usize]), "what": what, "do": fix })).collect::<Vec<_>>() });
    if !t.pages.is_empty() {
        let all: Vec<&Drawn> = t.pages.iter().flat_map(|l| &l.panels).collect();
        let skipped = all.iter().filter(|d| d.read.as_ref().is_some_and(|r| r.skip.is_some())).count();
        v["panels"] = json!({ "all": all.len(), "left_out": skipped, "used": used(&t).len() });
    }
    for (k, x) in out.as_object().unwrap() { v[k] = x.clone() }
    if must == 0 { v["next"] = json!(if t.auto { "story.sheet and story.film {\"quality\": \"animatic\"} for yourself, then on to the end" } else { "story.sheet and story.film {\"quality\": \"animatic\"}: show both to the user and wait for a yes" }) }
    Ok(v)
}
fn list(v: &[String]) -> String {
    if v.len() > 24 { format!("{} and {} more", v[..24].join(", "), v.len() - 24) } else { v.join(", ") }
}
/// "line 12: ..." -> `the line itself`: numbers of the joined script mean nothing to who writes scenes.
fn lines_named(t: &Story, n: &str) -> String {
    let Some(r) = n.strip_prefix("line ") else { return n.into() };
    let d = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
    match r[..d].parse().ok().and_then(|l| scene_at(t, l)) { Some((x, Some(l))) => format!("scene \"{}\", `{}`{}", x.name, genga_anime::shot::short(l), &r[d..]), _ => n.into() }
}
/// Panels that a line of the script names.
fn used(t: &Story) -> IndexSet<(usize, usize)> {
    t.scenes.iter().flat_map(|x| &x.script).flat_map(|l| refs(l)).filter_map(|r| t.panel(&r).ok()).collect()
}
fn refs(l: &str) -> Vec<String> {
    l.match_indices("\"ref\"").filter_map(|(i, _)| { let r = l[i + 5..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?; Some(r[..r.find('"')?].to_string()) }).collect()
}
/// Is the film what is printed?
fn panels(t: &Story, add: &mut impl FnMut(u8, String, &str)) {
    if t.pages.is_empty() || t.scenes.is_empty() { return }
    let used = used(t);
    let missing: Vec<String> = t.pages.iter().enumerate().flat_map(|(i, l)| l.panels.iter().enumerate().filter(|(_, d)| d.read.as_ref().is_some_and(|r| r.skip.is_none())).map(move |(k, _)| (i, k))).filter(|x| !used.contains(x)).map(|(i, k)| id(i, k)).collect();
    if !missing.is_empty() { add(1, format!("panels that no shot comes from: {}", list(&missing)), "write a shot for each with {\"ref\": \"p1.2\"} at the end of the line, or leave it out: manga.read {\"panels\": {\"p1.2\": {\"skip\": \"why\"}}}") }
    let order: Vec<(usize, usize)> = t.scenes.iter().flat_map(|x| &x.script).filter(|l| l.trim_start_matches(['&', ' ']).starts_with("SHOT")).flat_map(|l| refs(l)).filter_map(|r| t.panel(&r).ok()).collect();
    if let Some(w) = order.windows(2).find(|w| w[0] > w[1]) { add(1, format!("{} comes after {}: not the printed order", id(w[1].0, w[1].1), id(w[0].0, w[0].1)), "right if it is meant as a memory or a dream; otherwise story.set") }
    // every bubble, word for word, in its order
    let (cast, places): (Vec<String>, Vec<String>) = (t.cast.keys().cloned().collect(), t.places.keys().cloned().collect());
    let (beats, _) = read_script(&script(t), &Known { cast: &cast, places: &places });
    let said: Vec<(String, Option<String>)> = beats.iter().filter_map(|b| if let What::Say { who, text, .. } = &b.what { Some((plain(text), who.clone())) } else { None }).collect();
    let mut at = 0;
    for (i, l) in t.pages.iter().enumerate() { for (k, d) in l.panels.iter().enumerate() {
        let Some(r) = d.read.as_ref().filter(|r| r.skip.is_none()) else { continue };
        for b in &r.says {
            let want = plain(&b.text);
            if want.is_empty() { continue }
            match said.iter().enumerate().skip(at).find(|(_, x)| x.0 == want).map(|x| x.0).or_else(|| said.iter().position(|x| x.0 == want)) {
                None => add(1, format!("{}: \"{}\" ({}) is not in the film word for word", id(i, k), b.text, b.who), "story.set: say it as it is printed"),
                Some(j) => {
                    if j < at { add(1, format!("{}: \"{}\" comes too early", id(i, k), b.text), "story.set: the printed order") }
                    if said[j].1.as_ref().is_some_and(|w| !w.eq_ignore_ascii_case(&b.who)) { add(1, format!("{}: \"{}\" is said by {}, not by {}", id(i, k), b.text, b.who, said[j].1.as_deref().unwrap_or("")), "story.set corrects who speaks") }
                    at = at.max(j + 1);
                }
            }
        }
    } }
}

pub(super) fn register(r: &mut Registry) {
    r.op("story.new", new);
    r.op("story.set", set);
    r.op("story.info", info).read_only();
    r.op("story.check", check).read_only();
}
