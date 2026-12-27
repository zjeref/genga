//! Voices: who sounds how, and the files that were spoken.

use super::{data::*, speaker};
use crate::*;
use genga_anime::shot::{Beat, Known, Voice, What, read_script};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// The voice of somebody as it was given: words, or {"like": words, "seed": 3, "speed": 1.1}.
pub fn given(_: &Session, v: &Value) -> Result<Value> {
    let m = match v {
        Value::String(t) => Json::from_iter([("like".to_string(), json!(t))]),
        Value::Object(m) => m.clone(),
        _ => return Err(Error::invalid("a voice is described in words: {\"like\": \"a girl of 16, bright, a little hoarse\"}")),
    };
    const KEYS: [&str; 3] = ["like", "seed", "speed"];
    if let Some(k) = m.keys().find(|k| !KEYS.contains(&&***k)) { return Err(Error::not_found("word for a voice", k, KEYS)) }
    if m.get("like").and_then(|l| l.as_str()).is_none_or(|l| l.trim().is_empty()) { return Err(Error::invalid("say how the voice sounds: {\"like\": \"an old man, deep and slow\"}")) }
    if let Some(x) = m.get("speed") && !x.as_f64().is_some_and(|x| (0.5..=2.0).contains(&x)) { return Err(Error::invalid(format!("speed {x}: 0.5 to 2, 1 is normal"))) }
    if let Some(x) = m.get("seed") && x.as_u64().is_none() { return Err(Error::invalid("seed is a whole number")) }
    Ok(Value::Object(m))
}
/// How somebody sounds: as chosen, or as far as age and gender tell.
fn sound_of(t: &Story, who: &str) -> Value {
    let c = t.person(who).map(|n| &t.cast[n]);
    if let Some(v) = c.and_then(|c| c.get("voice")).filter(|v| v["like"].is_string()) { return v.clone() }
    if who.eq_ignore_ascii_case("narrator") { return json!({ "like": "A woman of 40, warm and calm, telling a story." }) }
    let base = c.and_then(|c| c.get("preset")).and_then(|p| p.as_str()).and_then(|p| genga_anime::character::presets::cast().get(p).cloned()).unwrap_or(Value::Null);
    let of = |k: &str| c.and_then(|c| c.get(k)).cloned().unwrap_or(base[k].clone());
    let age = of("age").as_f64().unwrap_or(17.0);
    let man = of("gender").as_str() == Some("male");
    let kind = match (man, age) { (true, a) if a < 13.0 => "A boy", (false, a) if a < 18.0 => "A girl", (true, a) if a < 18.0 => "A teenage boy", (true, a) if a >= 65.0 => "An old man", (false, a) if a >= 65.0 => "An old woman", (true, _) => "A man", _ => "A woman" };
    json!({ "like": format!("{kind} of {age:.0}, clear and natural.") })
}
/// One line somebody says without a sound file of its own.
pub struct Line { pub scene: usize, pub at: usize, pub who: String, pub text: String, pub how: Option<String>, pub way: Voice, pub file: String }

pub fn beats_of(t: &Story, x: &SceneText) -> Vec<Beat> {
    let (cast, places): (Vec<String>, Vec<String>) = (t.cast.keys().cloned().collect(), t.places.keys().cloned().collect());
    read_script(&x.script.join("\n"), &Known { cast: &cast, places: &places }).0
}
/// Everything that is said without a file, with the file it gets.
pub fn lines(t: &Story) -> Vec<Line> {
    let mut v = vec![];
    for (i, x) in t.scenes.iter().enumerate() {
        for b in beats_of(t, x) {
            let What::Say { who, text, audio: None, feeling, voice: way, .. } = b.what else { continue };
            let who = who.unwrap_or_else(|| "NARRATOR".into());
            let key = genga_anime::act::seed_of(&format!("{}|{text}|{}|{way:?}|{}", sound_of(t, &who), feeling.as_deref().unwrap_or(""), t.language));
            let file = format!("{}voice/{}_{:08x}.wav", t.folder, slug(&who), key as u32);
            v.push(Line { scene: i, at: b.line - 1, who, text, how: feeling, way, file });
        }
    }
    v
}
/// The whole script, with the files that have been spoken already behind their lines.
pub fn with_sound(t: &Story, s: &Session) -> String {
    let mut u = t.clone();
    for l in lines(t) {
        if !s.doc.resolve_path(&l.file).exists() { continue }
        let x = &mut u.scenes[l.scene].script[l.at];
        // before the {...} at the end
        let cut = if x.ends_with('}') { x.match_indices('{').map(|m| m.0).find(|i| serde_json::from_str::<Json>(&x[*i..]).is_ok()).unwrap_or(x.len()) } else { x.len() };
        *x = format!("{} [{}] {}", x[..cut].trim_end(), l.file, &x[cut..]).trim_end().to_string();
    }
    script(&u)
}
/// What is missing for the sound.
pub fn open(_: &Session, t: &Story, mute: usize, add: &mut impl FnMut(u8, String, &str)) {
    let speakers: IndexSet<String> = lines(t).into_iter().map(|l| l.who).collect();
    let none: Vec<&str> = speakers.iter().filter(|n| t.person(n).is_none_or(|n| !t.cast[n].contains_key("voice"))).map(|n| &**n).collect();
    if !none.is_empty() { add(2, format!("no voice is chosen for {}", none.join(", ")), "story.set {\"cast\": {name: {\"voice\": \"a girl of 16, bright, a little hoarse\"}}}") }
    if mute > 0 { add(2, format!("{mute} lines have no sound yet: they last as long as their text needs, with moving lips and subtitles"), if speaker::ready() { "voice.say {} speaks them all; or name files at the end of the lines, [mira1.wav]" } else { "voice.setup shows what a voice needs; or name files at the end of the lines, [mira1.wav]" }) }
}

/// Feelings as somebody who speaks is told them; the names are those of the faces.
const FEELINGS: [(&str, &str); 29] = [
    ("neutral", "Speaks calmly."), ("happy", "Speaks happily."), ("smile", "Speaks with a smile."), ("gentle", "Speaks gently and warmly."),
    ("relieved", "Speaks with relief, letting out a breath."), ("overjoyed", "Speaks overjoyed, almost laughing."), ("braveSmile", "Smiles through tears, the voice trembles a little."),
    ("excited", "Speaks fast and excited."), ("laugh", "Speaks laughing."), ("sad", "Speaks sadly and slowly."), ("tearful", "Speaks close to tears."), ("sobbing", "Speaks while sobbing."),
    ("cry", "Cries while speaking."), ("worried", "Speaks worried and unsure."), ("callOut", "Calls out loudly over a distance."), ("terrified", "Speaks in terror, breathless."),
    ("scared", "Speaks frightened, the voice shakes."), ("furious", "Shouts in rage."), ("angry", "Speaks angrily."), ("annoyed", "Speaks annoyed."), ("serious", "Speaks seriously and firmly."),
    ("shout", "Shouts loudly."), ("surprised", "Speaks surprised."), ("stunned", "Speaks stunned, very quietly."), ("shy", "Speaks shyly and quietly."), ("tired", "Speaks tired and slowly."),
    ("thinking", "Speaks slowly, as if thinking aloud."), ("proud", "Speaks proudly."), ("disgust", "Speaks with disgust."),
];
/// What the speaker is told, and how loud the line becomes.
fn manner(how: Option<&str>, way: Voice) -> (String, f32) {
    let mood = how.and_then(genga_anime::act::mood).map(|m| m.words[0]);
    let mut say = match (how, mood) {
        (_, Some(m)) => FEELINGS.iter().find(|f| f.0 == m).map_or("Speaks naturally.".into(), |f| f.1.to_string()),
        (Some(h), None) if !h.trim().is_empty() => format!("Speaks like this: {}.", h.trim().trim_end_matches('.')),
        _ => "Speaks naturally.".into(),
    };
    let loud = match (way, mood) {
        (Voice::Whisper, _) => { say += " Whispers very quietly."; 0.055 }
        (Voice::Shout, m) => { if m != Some("shout") { say += " Shouts loudly." } 0.14 }
        (_, Some("callOut" | "furious" | "shout" | "terrified")) => 0.14,
        (_, Some("stunned" | "shy" | "tearful")) => 0.075,
        _ => 0.1,
    };
    (say, loud)
}
/// Languages of the model, and a calm sentence to find a voice with. Each is said once per person and kept.
const LANGUAGES: [(&str, &str, &str); 10] = [
    ("en", "English", "Good morning. I have been waiting here since the first train came in, and I am not in a hurry."),
    ("ja", "Japanese", "おはようございます。始発の電車が来たときからここで待っていますが、急いではいません。"),
    ("zh", "Chinese", "早上好。第一班火车进站的时候我就在这里等了，不过我一点也不着急。"),
    ("ko", "Korean", "좋은 아침입니다. 첫 기차가 들어올 때부터 여기서 기다리고 있었지만, 급하지는 않아요."),
    ("de", "German", "Guten Morgen. Ich warte hier, seit der erste Zug gekommen ist, und ich habe es nicht eilig."),
    ("fr", "French", "Bonjour. J'attends ici depuis l'arrivée du premier train, et rien ne presse."),
    ("ru", "Russian", "Доброе утро. Я жду здесь с тех пор, как пришёл первый поезд, и никуда не спешу."),
    ("pt", "Portuguese", "Bom dia. Estou à espera aqui desde que chegou o primeiro comboio, e não tenho pressa."),
    ("es", "Spanish", "Buenos días. Llevo esperando aquí desde que llegó el primer tren, y no tengo prisa."),
    ("it", "Italian", "Buongiorno. Aspetto qui da quando è arrivato il primo treno, e non ho fretta."),
];
fn language(l: &str) -> Result<&'static (&'static str, &'static str, &'static str)> {
    let k = l.trim().to_lowercase();
    LANGUAGES.iter().find(|x| x.0 == k.split(['-', '_']).next().unwrap_or("") || x.1.to_lowercase() == k).ok_or_else(|| Error::invalid(format!("the voices speak {}, not \"{l}\". Files of your own can be put behind the lines: `Mira: ... [mira1.wav]`", LANGUAGES.map(|x| format!("{} ({})", x.0, x.1)).join(", "))))
}
/// How high a voice usually is, in Hz, after its description: "a girl of 16, bright" -> 215 to 330.
fn height(like: &str) -> Option<[f32; 2]> {
    let w: Vec<String> = like.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).map(String::from).collect();
    let has = |v: &[&str]| w.iter().any(|x| v.contains(&&**x));
    let man = if has(&["man", "boy", "male", "gentleman", "grandfather", "father"]) { true } else if has(&["woman", "girl", "female", "lady", "grandmother", "mother"]) { false } else { return None };
    let age = w.iter().find_map(|x| x.trim_end_matches("year").parse::<f32>().ok()).unwrap_or(if has(&["little", "small", "child"]) { 7.0 } else if has(&["girl", "boy"]) { 15.0 } else if has(&["old", "elderly", "grandfather", "grandmother"]) { 70.0 } else { 35.0 });
    let [a, b] = match (man, age) { (_, a) if a < 12.0 => [240.0, 380.0], (true, a) if a < 18.0 => [105.0, 210.0], (true, _) => [78.0, 160.0], (false, a) if a < 20.0 => [215.0, 330.0], (false, a) if a < 60.0 => [160.0, 265.0], _ => [140.0, 245.0] };
    let k = if has(&["deep", "low"]) { [0.85, 0.9] } else if has(&["high", "squeaky"]) { [1.1, 1.25] } else { [1.0, 1.0] };
    Some([a * k[0], b * k[1]])
}
/// Somebody's voice for the program: description, seed, and where it is kept.
fn job_voice(s: &Session, folder: &str, who: &str, v: &Value, l: &(&str, &str, &str)) -> (String, Value) {
    let mut like = v["like"].as_str().unwrap_or("").trim().trim_end_matches('.').to_string() + ".";
    if let Some(c) = like.get(..1).map(|c| c.to_uppercase()) { like.replace_range(..1, &c) }
    let seed = v["seed"].as_u64().unwrap_or(1);
    let file = format!("{folder}voice/cast/{}_{:08x}", slug(who), genga_anime::act::seed_of(&format!("{like}|{seed}|{}", l.0)) as u32);
    let at = |e: &str| s.doc.resolve_path(&format!("{file}.{e}"));
    (format!("{who}|{seed}"), json!({ "like": like, "seed": seed, "pitch": height(&like), "code": at("json"), "wav": at("wav"), "text": l.2, "language": l.1 }))
}

/// Install the program that speaks: lists what will be downloaded, from where, how big and under which licence. Nothing is loaded before `confirm` is true. Goes on where it stopped; checksums are checked. It makes voices from words, never after a real person.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetUp {
    /// true: download now. The person who uses this computer should have seen the list and the licences
    #[serde(default)]
    confirm: bool,
    /// folder that has the files of the model already, instead of the network
    from: Option<String>,
}
fn set_up(s: &mut Session, p: SetUp) -> Result<Value> {
    speaker::supported()?;
    if p.confirm && !speaker::ready() {
        let from = p.from.map(|f| s.doc.resolve_path(&f)).filter(|f| f.is_dir());
        std::fs::create_dir_all(speaker::home()).map_err(|e| Error::io(speaker::home(), e))?;
        speaker::install(s, from.as_deref())?;
    }
    Ok(json!({ "installed": speaker::ready(), "folder": speaker::home(), "needs": speaker::list(), "graphics_card": "NVIDIA, about 4.7 GB of its memory while it speaks; about 3 seconds of work for one second of speech",
        "next": if speaker::ready() { "voice.cast lets everybody of the story say a sentence" } else { "show this list to the user; after a yes: voice.setup {\"confirm\": true}" } }))
}
/// Who sounds how: the voices of the story with their description and the file of their first sentence, the languages, and whether the program that speaks is installed.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct List {}
fn list(s: &mut Session, _: List) -> Result<Value> {
    let t = find(s)?.unwrap_or_default();
    let l = language(&t.language).unwrap_or(&LANGUAGES[0]);
    let open = lines(&t);
    let mut names: IndexSet<String> = t.cast.keys().cloned().collect();
    names.extend(open.iter().map(|l| t.person(&l.who).cloned().unwrap_or(l.who.clone())));
    let voices: Vec<Value> = names.iter().map(|n| {
        let v = sound_of(&t, n);
        let j = job_voice(s, &t.folder, n, &v, l).1;
        let wav = j["wav"].as_str().unwrap_or("").to_string();
        let mine: Vec<&Line> = open.iter().filter(|l| l.who.eq_ignore_ascii_case(n)).collect();
        json!({ "name": n, "like": v["like"], "chosen": t.person(n).is_some_and(|k| t.cast[k].contains_key("voice")), "seed": j["seed"], "sample": if std::path::Path::new(&wav).exists() { json!(wav) } else { Value::Null }, "lines": mine.len(), "spoken": mine.iter().filter(|l| s.doc.resolve_path(&l.file).exists()).count() })
    }).collect();
    Ok(json!({ "installed": speaker::ready(), "language": t.language, "languages": LANGUAGES.map(|l| l.0), "voices": voices, "describe": "gender, age, pitch, pace, character: \"a girl of 16, bright and quick, a little hoarse\", \"an old man, deep, slow and kind\"; no names of real people" }))
}
/// Give people of the story their voices and hear them: everybody says one calm sentence, kept as a file, and every line of the film is later spoken by exactly this voice. `takes` makes several to choose from. You cannot hear them: let the user listen, then `voice.cast {"voices": {"Mira": {"seed": 2}}}` keeps the second.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CastVoices {
    /// {"Mira": "a girl of 16, bright, a little hoarse"} or {"Mira": {"like": "...", "seed": 2, "speed": 1.1}}; default: everybody who speaks
    voices: Option<Json>,
    /// how many different ones to choose from, 1 to 5
    #[serde(default = "one")]
    takes: u64,
}
fn one() -> u64 { 1 }
fn cast(s: &mut Session, p: CastVoices) -> Result<Value> {
    let mut t = get(s)?;
    if !(1..=5).contains(&p.takes) { return Err(Error::invalid("takes is 1 to 5")) }
    let l = language(&t.language)?;
    let mut names: IndexSet<String> = IndexSet::new();
    for (n, v) in p.voices.iter().flatten() {
        let key = if n.eq_ignore_ascii_case("narrator") { t.person(n).cloned().unwrap_or("NARRATOR".into()) } else { t.person(n).cloned().ok_or_else(|| Error::not_found("name in the cast", n, t.cast.keys().map(|k| &**k)))? };
        let mut now = if v.is_string() { json!({}) } else { sound_of(&t, &key) };
        let more = if v.is_object() && v.get("like").is_none() { let mut m = v.clone(); m["like"] = now["like"].clone(); m } else { v.clone() };
        for (k, x) in given(s, &more)?.as_object().into_iter().flatten() { now[k.as_str()] = x.clone() }
        t.cast.entry(key.clone()).or_default().insert("voice".into(), now);
        names.insert(key);
    }
    if names.is_empty() { names = lines(&t).into_iter().map(|l| t.person(&l.who).cloned().unwrap_or(l.who)).collect() }
    if names.is_empty() { return Err(Error::invalid("nobody speaks in the script yet; name somebody: voice.cast {\"voices\": {\"Mira\": \"a girl of 16, bright\"}}")) }
    for n in &names {
        if !t.cast.get(n).is_some_and(|c| c.contains_key("voice")) {
            let v = sound_of(&t, n);
            s.note(format!("no voice was described for {n}; \"{}\" is used", v["like"].as_str().unwrap_or("")));
            t.cast.entry(n.clone()).or_default().insert("voice".into(), v);
        }
    }
    put(s, &t)?;
    let mut voices = Json::new();
    let mut files: Vec<Value> = vec![];
    for n in &names {
        let v = t.cast[n]["voice"].clone();
        let first = v["seed"].as_u64().unwrap_or(1);
        for k in 0..p.takes {
            let mut w = v.clone();
            w["seed"] = json!(first + k);
            let (key, j) = job_voice(s, &t.folder, n, &w, l);
            files.push(json!({ "name": n, "seed": first + k, "file": j["wav"] }));
            if !j["code"].as_str().is_some_and(|f| std::path::Path::new(f).exists()) { voices.insert(key, j); }
        }
    }
    if !voices.is_empty() { speaker::speak(s, json!({ "voices": voices, "lines": [] }), |v| if let Some(f) = files.iter_mut().find(|f| f["file"] == v["path"]) { f["pitch"] = v["pitch"].clone(); if v["doubtful"] == true { f["doubtful"] = json!("too high or too low for the description, or cut off: try another seed or other words") } })? }
    Ok(json!({ "voices": files, "says": l.2, "next": if p.takes > 1 { "let the user listen; voice.cast {\"voices\": {name: {\"seed\": n}}} keeps one" } else { "let the user listen; other words or another seed make another voice. Then voice.say {} speaks every line of the story" } }))
}
/// Speak the lines of the story, or one text into a file. Without `text`: every line of the story that has no sound yet, each with its feeling and always in the voice of its person; lines that are finished are kept, so it can be stopped and called again, and a changed line is the only one that is spoken anew. With `text`: one line into a file. The film is planned anew by story.sheet or story.film: lips and cuts follow the sound.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Say {
    text: Option<String>,
    /// somebody of the cast, or a description: "an old man, deep and slow"
    voice: Option<Value>,
    /// a feeling ("worried", "furious"), "whispering", "shouting", or in your words: "out of breath, almost laughing"
    #[serde(alias = "emotion")]
    how: Option<String>,
    /// 0.5 to 2, default 1: slower or faster at the same pitch
    speed: Option<f32>,
    /// default: the language of the story
    language: Option<String>,
    /// default: a new file in the folder "voice"
    path: Option<String>,
    /// only the lines of these scenes
    scenes: Option<Vec<String>>,
    /// another try of the same line: 2, 3 ...
    take: Option<u64>,
    /// speak lines anew that have a sound already
    #[serde(default)]
    again: bool,
}
fn say(s: &mut Session, p: Say) -> Result<Value> {
    let t = find(s)?;
    let folder = t.as_ref().map_or("//".to_string(), |t| t.folder.clone());
    let l = language(p.language.as_deref().or(t.as_ref().map(|t| &*t.language)).unwrap_or("en"))?;
    let pace = |v: &Value| v["speed"].as_f64().unwrap_or(1.0);
    if let Some(x) = p.speed && !(0.5..=2.0).contains(&x) { return Err(Error::invalid(format!("speed {x}: 0.5 to 2, 1 is normal"))) }
    let (mut voices, mut jobs, mut who) = (Json::new(), vec![], vec![]);
    if let Some(text) = &p.text {
        if text.trim().is_empty() { return Err(Error::invalid("`text` is empty")) }
        let known = t.as_ref().and_then(|t| p.voice.as_ref()?.as_str().and_then(|n| t.person(n)).map(|n| (n.clone(), sound_of(t, n))));
        let (name, v) = match (known, &p.voice) {
            (Some(x), _) => x,
            (None, Some(v)) => { let v = given(s, v)?; (slug(v["like"].as_str().unwrap_or("voice")).chars().take(24).collect(), v) }
            (None, None) => return Err(Error::invalid("who says it? `voice`: a name of the cast, or a description like \"a girl of 16, bright\"")),
        };
        let way = match p.how.as_deref().map(|h| h.trim().to_lowercase()).as_deref() { Some(h) if h.starts_with("whisper") => Voice::Whisper, Some(h) if h.starts_with("shout") || h.starts_with("yell") => Voice::Shout, _ => Voice::Normal };
        let (how, loud) = manner(p.how.as_deref().filter(|_| way == Voice::Normal), way);
        let file = p.path.clone().unwrap_or_else(|| format!("{folder}voice/{}_{:08x}.wav", slug(&name), genga_anime::act::seed_of(&format!("{v}|{text}|{how}|{}|{:?}|{:?}", l.0, p.speed, p.take)) as u32));
        let (key, j) = job_voice(s, &folder, &name, &v, l);
        voices.insert(key.clone(), j);
        jobs.push(json!({ "voice": key, "text": text, "language": l.1, "how": how, "loud": loud, "speed": super::super::num(p.speed.unwrap_or(pace(&v) as f32)), "take": p.take.unwrap_or(1), "path": s.doc.resolve_path(&file) }));
        who.push((name, text.clone()));
    } else {
        let t = t.ok_or_else(|| Error::invalid("there is no story in this document: give `text` and `voice`, or begin with story.new"))?;
        for n in p.scenes.iter().flatten() { if !t.scenes.iter().any(|x| x.name.eq_ignore_ascii_case(n)) { return Err(Error::not_found("scene", n, t.scenes.iter().map(|x| &*x.name))) } }
        let mut seen = IndexSet::new();
        for q in lines(&t) {
            if p.scenes.as_ref().is_some_and(|v| !v.iter().any(|n| n.eq_ignore_ascii_case(&t.scenes[q.scene].name))) { continue }
            let to = s.doc.resolve_path(&q.file);
            if to.exists() && !p.again || !seen.insert(q.file.clone()) { continue }
            let v = sound_of(&t, &q.who);
            let (how, loud) = manner(q.how.as_deref(), q.way);
            let (key, j) = job_voice(s, &folder, t.person(&q.who).unwrap_or(&q.who), &v, l);
            voices.insert(key.clone(), j);
            jobs.push(json!({ "voice": key, "text": q.text, "language": l.1, "how": how, "loud": loud, "speed": pace(&v), "path": to }));
            who.push((q.who, q.text));
        }
        if jobs.is_empty() { return Ok(json!({ "spoken": 0, "next": "every line has its sound" })) }
    }
    let mut files: Vec<Value> = vec![];
    let r = speaker::speak(s, json!({ "voices": voices, "lines": jobs }), |v| if let Some(i) = v["line"].as_u64() {
        let (n, x) = &who[i as usize];
        let mut f = json!({ "who": n, "text": x, "file": v["path"], "seconds": v["seconds"] });
        if v["doubtful"] == true { f["doubtful"] = json!("its length or its pitch does not fit: somebody should listen to it, or speak it again: voice.say with this text, voice and path, and `take` 2") }
        files.push(f)
    });
    if let Err(e) = r { return Err(if files.is_empty() { e } else { Error::other(format!("{e} ({} of {} lines are finished and kept)", files.len(), who.len())) }) }
    let sum: f64 = files.iter().filter_map(|f| f["seconds"].as_f64()).sum();
    Ok(json!({ "spoken": files.len(), "seconds": (sum * 10.0).round() / 10.0, "files": files }))
}

pub(super) fn register(r: &mut Registry) {
    r.op("voice.setup", set_up);
    r.op("voice.list", list).read_only();
    r.op("voice.cast", cast);
    r.op("voice.say", say);
}
