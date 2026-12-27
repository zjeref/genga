//! The film script: one line of text for everything that happens, read into beats.
//!
//! The reader knows the cast and the places; what it does not understand it reports with the line, and all
//! mistakes at once. What the beats do is up to `film.plan`.

use super::{Angle, Move, Size, plain};
use crate::act::{GESTURES, POSES, gait, gesture, mood};
use genga_core::*;
use serde_json::{Map, Value, json};

/// One line that does something.
#[derive(Clone, Debug, PartialEq)]
pub struct Beat {
    /// counted from 1
    pub line: usize,
    pub text: String,
    /// `&`: begins with the beat before instead of after it, this many seconds later
    pub with: Option<f32>,
    pub what: What,
    /// "ref" from the {...}: a note of the writer that comes back in the answers
    pub source: Option<Value>,
    /// what stands in {...} at the end of the line: more parameters for the operator
    pub extra: Map<String, Value>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Scene { place: Option<String> },
    /// where somebody is when the scene begins (or from here on, without a way there)
    Place { who: String, at: Option<Value>, facing: Option<Value>, on: Option<String>, pose: Option<String> },
    Say { who: Option<String>, text: String, audio: Option<String>, feeling: Option<String>, to: Option<String>, voice: Voice },
    /// an acting operator with its parameters
    Act { who: String, op: &'static str, params: Map<String, Value> },
    /// parameters of shot.add; `seconds` = at least that long
    Shot { params: Map<String, Value>, seconds: Option<f32> },
    Wait(f32),
    /// text over the picture: title, caption
    Text { style: &'static str, text: String, seconds: Option<f32> },
    /// a file or a kind; `None` = silence from here on
    Music { what: Option<String> },
    Sound { what: String },
    Effect { name: String, seconds: Option<f32> },
    /// moving air in m/s until the scene ends, for hair, clothes and cloth; where it blows to (or from): a direction [x, y] or a name
    Wind { speed: f32, to: Option<Value>, from: bool },
    /// any operator
    Op { op: String },
}
/// How a line is spoken.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Voice {
    #[default]
    Normal,
    Whisper,
    Shout,
    /// heard, but not seen speaking: from another room, a thought, a narrator
    Off,
}

/// What a line may refer to.
pub struct Known<'a> {
    pub cast: &'a [String],
    pub places: &'a [String],
}

const FORMS: &str = "a line is: `SCENE place`, `Name (feeling, to Other): what is said [file.wav]`, `Name walks to Other`, `SHOT close_up of Name, push_in`, `WAIT 1`, `TITLE text`, `MUSIC calm`, `SOUND door`, `EFFECT flash`, `WIND fresh to [1, 0]`, or an operator as {\"op\": ...}";

/// A line that cannot be done, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Mistake {
    pub line: usize,
    pub text: String,
    pub error: String,
}
impl std::fmt::Display for Mistake {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.line == 0 { write!(f, "{}: {}", self.text, self.error) } else { write!(f, "line {}: `{}`: {}", self.line, short(&self.text), self.error) }
    }
}
/// Read a script: what was understood, and every mistake with its line.
pub fn read(text: &str, known: &Known) -> (Vec<Beat>, Vec<Mistake>) {
    let mut beats = vec![];
    let mut wrong = vec![];
    for (i, raw) in text.lines().enumerate() {
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with("//") { continue }
        match line(l, known) {
            Ok((with, what, mut extra)) => {
                let source = extra.remove("ref");
                beats.push(Beat { line: i + 1, text: l.into(), with, what, source, extra })
            }
            Err(e) => wrong.push(Mistake { line: i + 1, text: l.into(), error: e.to_string() }),
        }
    }
    (beats, wrong)
}
/// The start of a long line.
pub fn short(l: &str) -> String {
    if l.chars().count() > 70 { format!("{}...", l.chars().take(67).collect::<String>()) } else { l.into() }
}

type Read = (Option<f32>, What, Map<String, Value>);
fn line(l: &str, known: &Known) -> Result<Read> {
    let (mut l, mut with) = (l.trim_start_matches("- ").trim(), None);
    if let Some(r) = l.strip_prefix('&') {
        // & or &0.5 or & -0.5
        let r = r.trim_start();
        let n = r.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))).unwrap_or(r.len());
        let (num, rest) = if r[..n].parse::<f32>().is_ok() { (r[..n].parse().unwrap(), r[n..].strip_prefix("s ").unwrap_or(&r[n..])) } else { (0.0, r) };
        with = Some(num);
        l = rest.trim();
    }
    let (l, mut extra) = tail(l)?;
    if l.is_empty() {
        let Some(Value::String(op)) = extra.remove("op") else { return Err(Error::invalid("an operator as JSON needs \"op\": {\"op\": \"effect.add\", \"effect\": \"flash\"}")) };
        return Ok((with, What::Op { op }, extra));
    }
    Ok((with, what(l, known)?, extra))
}
/// Text and the {...} behind it.
fn tail(l: &str) -> Result<(&str, Map<String, Value>)> {
    if !l.ends_with('}') { return Ok((l, Map::new())) }
    let mut last = None;
    for (i, _) in l.match_indices('{') {
        match serde_json::from_str::<Map<String, Value>>(&l[i..]) {
            Ok(m) => return Ok((l[..i].trim(), m)),
            Err(e) => last = last.or(Some(e)),
        }
    }
    Err(Error::invalid(format!("the {{...}} at the end is not valid JSON: {}", last.map_or("no opening brace".into(), |e| e.to_string()))))
}

fn what(l: &str, known: &Known) -> Result<What> {
    let (word, rest) = split(l);
    let key = word.trim_end_matches(':').to_lowercase();
    let is_cast = known.cast.iter().any(|c| c.eq_ignore_ascii_case(word.trim_end_matches(':')));
    let rest = rest.trim_start_matches([':', ' ']).trim();
    if !is_cast {
        match &*key {
            "scene" | "int." | "ext." | "place" => {
                let n = unquote(rest.split([',', '-']).next().unwrap_or("").trim());
                if n.is_empty() { return Ok(What::Scene { place: None }) }
                let whole = unquote(rest);
                let place = known.places.iter().find(|p| p.eq_ignore_ascii_case(whole) || p.eq_ignore_ascii_case(n));
                return match place {
                    Some(p) => Ok(What::Scene { place: Some(p.clone()) }),
                    None if known.places.is_empty() => Ok(What::Scene { place: None }),
                    None => Err(Error::not_found("place", n, known.places.iter().map(|p| &**p))),
                };
            }
            "shot" | "cut" | "camera" => return shot(rest, known),
            "wait" | "pause" | "beat" | "silence" | "hold" => {
                let t = if rest.is_empty() { Some(1.0) } else { time(rest) };
                return t.map(What::Wait).ok_or_else(|| Error::invalid("how long? `WAIT 1.5`"));
            }
            "title" | "caption" => {
                let (text, seconds) = timed(rest);
                if text.is_empty() { return Err(Error::invalid(format!("which text? `{} The Last Train`", key.to_uppercase()))) }
                return Ok(What::Text { style: if key == "title" { "title" } else { "lower_third" }, text: unquote(text).into(), seconds });
            }
            "music" => {
                let n = unquote(rest);
                return Ok(What::Music { what: (!matches!(&*n.to_lowercase(), "" | "off" | "stop" | "none" | "out")).then(|| n.into()) });
            }
            "sound" | "sfx" => return if rest.is_empty() { Err(Error::invalid("which sound? A file or a kind: `SOUND door.wav`, `SOUND thunder`")) } else { Ok(What::Sound { what: unquote(rest).into() }) },
            "effect" | "fx" => {
                let (n, seconds) = timed(rest);
                return if n.is_empty() { Err(Error::invalid("which effect? `EFFECT flash`, `EFFECT shake 0.6s`")) } else { Ok(What::Effect { name: plain(n), seconds }) };
            }
            "wind" => {
                let how = || Error::invalid("which wind? `WIND breeze`, `WIND fresh to [1, 0]`, `WIND storm from Gate`, `WIND 6` (metres per second), `WIND off`");
                let (n, dir) = rest.split_once(" to ").map(|(a, b)| (a, Some((b, false)))).or_else(|| rest.split_once(" from ").map(|(a, b)| (a, Some((b, true))))).unwrap_or((rest, None));
                let n = plain(n);
                let speed = match n.as_str() {
                    "breeze" | "light" | "gentle" | "" => 3.0,
                    "fresh" => 7.0,
                    "strong" => 10.0,
                    "storm" | "gale" => 15.0,
                    "off" | "none" | "stop" => 0.0,
                    n => n.trim_end_matches("m/s").trim_end_matches(['_', ' ']).parse().ok().filter(|v: &f32| (0.0..=60.0).contains(v)).ok_or_else(how)?,
                };
                let to = dir.map(|(d, _)| if d.trim().starts_with('[') { serde_json::from_str::<Vec<f32>>(d).ok().filter(|v| (2..=3).contains(&v.len())).map(|v| json!(v)).ok_or_else(how) } else { Ok(json!(unquote(d))) }).transpose()?;
                return Ok(What::Wind { speed, to, from: dir.is_some_and(|d| d.1) });
            }
            "fade" => {
                let (n, seconds) = timed(rest);
                let name = match plain(n).as_str() { "in" => "fade_in", "out" | "" | "to_black" => "fade_out", _ => return Err(Error::invalid("`FADE IN` or `FADE OUT`, with a time if you like: `FADE OUT 1.5s`")) };
                return Ok(What::Effect { name: name.into(), seconds });
            }
            "narrator" | "voice" | "v.o." if l.contains(':') => return say(l, None, known),
            _ => {}
        }
    }
    // somebody of the cast, longest name first
    let mut cast: Vec<&String> = known.cast.iter().collect();
    cast.sort_by_key(|c| std::cmp::Reverse(c.len()));
    let low = l.to_lowercase();
    let Some(who) = cast.into_iter().find(|c| low.strip_prefix(&c.to_lowercase()).is_some_and(|r| !r.starts_with(|x: char| x.is_alphanumeric()))) else {
        if let Some(c) = l.split(':').next().filter(|c| l.contains(':') && c.len() < 60) {
            let name = c.split('(').next().unwrap_or(c).trim();
            return Err(Error::invalid(format!("{} speaks, but is not in the cast; {}", quote(name), Error::not_found("character", name, known.cast.iter().map(|c| &**c)))));
        }
        if known.cast.is_empty() { return Err(Error::invalid("nobody is in the cast yet: \"cast\": {\"Mira\": {\"preset\": \"girl\"}}")) }
        return Err(Error::invalid(format!("does not start with a name of the cast ({}) or a known word; {FORMS}", known.cast.join(", "))));
    };
    let rest = l[who.len()..].trim_start();
    // Name: or Name (how):
    let after = rest.strip_prefix('(').and_then(|r| r.split_once(')')).map_or(rest, |x| x.1.trim_start());
    if after.starts_with(':') { return say(l, Some(who), known) }
    action(who, rest.strip_prefix("'s ").unwrap_or(rest), known)
}
fn quote(s: &str) -> String {
    format!("\"{s}\"")
}
fn split(l: &str) -> (&str, &str) {
    l.split_once(char::is_whitespace).map_or((l, ""), |(a, b)| (a, b.trim()))
}
fn unquote(s: &str) -> &str {
    s.trim().trim_matches(['"', '“', '”']).trim()
}
/// "1.5", "1.5s", "2 seconds", "for 2 s"
fn time(s: &str) -> Option<f32> {
    let s = s.trim().trim_start_matches("for ").trim();
    let n = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let t: f32 = s[..n].parse().ok()?;
    (matches!(s[n..].trim(), "" | "s" | "sec" | "secs" | "second" | "seconds") && t < 3600.0).then_some(t)
}
/// Text and a time at its end: "flash 0.5s", "The End, 3 s", "dances for 4 seconds". The unit is needed.
fn timed(s: &str) -> (&str, Option<f32>) {
    let s = s.trim();
    let low = s.to_lowercase();
    let Some(cut) = ["seconds", "second", "secs", "sec", "s"].iter().find_map(|u| low.strip_suffix(u).map(str::len)) else { return (s, None) };
    let head = &s[..cut].trim_end();
    let start = head.rfind(|c: char| !(c.is_ascii_digit() || c == '.')).map_or(0, |i| i + head[i..].chars().next().unwrap().len_utf8());
    match head[start..].parse::<f32>() {
        Ok(t) if start == 0 || head[..start].ends_with([' ', ',', '(']) => {
            let r = head[..start].trim_end_matches([' ', ',', '(']);
            (r.strip_suffix(" for").unwrap_or(r).trim_end(), Some(t))
        }
        _ => (s, None),
    }
}
/// Commas that are not inside [x, y].
fn outside_brackets() -> impl FnMut(char) -> bool {
    let mut deep = 0;
    move |c| {
        deep += (c == '[') as i32 - (c == ']') as i32;
        c == ',' && deep == 0
    }
}
/// The cast member of this name, however it is written.
fn cast<'a>(n: &str, known: &Known<'a>) -> Option<&'a String> {
    let n = unquote(n).trim_end_matches("'s").trim_end_matches('.');
    known.cast.iter().find(|c| c.eq_ignore_ascii_case(n))
}
/// A place in the text: [x, y], a member of the cast, or any other name as it stands.
fn target(s: &str, known: &Known) -> Result<Value> {
    let s = unquote(s.trim().trim_end_matches(['.', '!', ',']));
    if s.starts_with('[') {
        let v: Value = serde_json::from_str(s).map_err(|_| Error::invalid(format!("`{s}` is not a place; write [x, y] in metres")))?;
        return match v.as_array() {
            Some(a) if (2..=3).contains(&a.len()) && a.iter().all(Value::is_number) => Ok(v),
            _ => Err(Error::invalid(format!("`{s}` is not a place; write [x, y] in metres"))),
        };
    }
    if s.is_empty() { return Err(Error::invalid("the name at the end is missing")) }
    if let Some(c) = cast(s, known) { return Ok(json!(c)) }
    let n = ["the ", "The ", "a ", "an ", "his ", "her ", "their "].iter().find_map(|p| s.strip_prefix(p)).unwrap_or(s);
    Ok(json!(cast(n, known).map_or(n, |c| c)))
}

fn say(l: &str, who: Option<&String>, known: &Known) -> Result<What> {
    let (head, text) = l.split_once(':').unwrap();
    // a bracket inside the (how) may hold a colon; names do not
    let how = head.split_once('(').map(|(_, h)| h.trim().trim_end_matches(')'));
    let mut text = text.trim();
    let mut audio = None;
    if let Some((t, f)) = text.strip_suffix(']').and_then(|t| t.rsplit_once('[')) && f.contains('.') {
        audio = Some(unquote(f).to_string());
        text = t.trim();
    }
    let text = unquote(text);
    if text.is_empty() && audio.is_none() { return Err(Error::invalid("nothing is said: `Name: text`, or `Name: text [file.wav]`")) }
    let (mut feeling, mut to, mut voice) = (None, None, if who.is_none() { Voice::Off } else { Voice::Normal });
    for h in how.into_iter().flat_map(|h| h.split([',', ';'])).map(str::trim).filter(|h| !h.is_empty()) {
        let low = h.to_lowercase();
        let word = low.trim_start_matches("in a ").trim_end_matches(" voice");
        if let Some(n) = low.strip_prefix("to ") {
            let n = n.trim();
            to = Some(if matches!(n, "himself" | "herself" | "themself" | "self" | "everyone" | "all" | "camera" | "the camera") { n.trim_start_matches("the ").to_string() } else { cast(n, known).cloned().ok_or_else(|| Error::not_found("character", n, known.cast.iter().map(|c| &**c)))? });
        } else if word.starts_with("whisper") || word == "quietly" || word == "mumbling" {
            voice = Voice::Whisper;
        } else if matches!(word, "off" | "off-screen" | "offscreen" | "o.s." | "v.o." | "voice over" | "voice-over" | "thinks" | "thought") {
            voice = Voice::Off;
        } else {
            if word.starts_with("shout") || word.starts_with("yell") || word == "loud" { voice = Voice::Shout }
            if mood(word).is_none() && word != "loud" {
                return Err(Error::invalid(format!("how is \"{h}\" said? {}; besides feelings: whispering, shouting, off, to Name", Error::not_found("feeling", h, crate::act::MOODS.iter().map(|m| m.words[0])))));
            }
            if word != "loud" { feeling = Some(word.to_string()) }
        }
    }
    Ok(What::Say { who: who.cloned(), text: text.into(), audio, feeling, to, voice })
}

/// Words that say nothing here.
const FILL: &[&str] = &["the", "a", "an", "his", "her", "their", "of", "on", "at", "to", "up", "in", "and", "then", "with", "it", "around", "slowly", "quickly", "suddenly"];

fn action(who: &str, l: &str, known: &Known) -> Result<What> {
    // (manner), taken out wherever it stands
    let (mut l, mut manner) = (l.trim().trim_end_matches('.').to_string(), None);
    if let (Some(a), Some(b)) = (l.find('('), l.rfind(')')) && a < b {
        manner = Some(l[a + 1..b].trim().to_lowercase());
        l = format!("{} {}", l[..a].trim(), l[b + 1..].trim()).trim().to_string();
    }
    let (body, seconds) = timed(&l);
    let (mut verb, rest) = split(body);
    let mut rest = rest.trim();
    let low = verb.to_lowercase();
    if low == "is" || low == "starts" || low == "begins" || low == "stands" && rest.starts_with("at ") {
        // "is at [0, 1] facing Ken", "is happy"
        (verb, rest) = split(rest);
        if low == "stands" { (verb, rest) = ("at", split(body).1.strip_prefix("at ").unwrap()) }
    }
    let v = verb.to_lowercase();
    let stem = |v: &str| -> String {
        let s = v.strip_suffix("ies").map(|x| format!("{x}y")).or_else(|| ["ches", "shes", "sses", "xes", "zzes"].iter().any(|e| v.ends_with(e)).then(|| v[..v.len() - 2].to_string()));
        s.unwrap_or_else(|| if v.ends_with('s') && !v.ends_with("ss") { v[..v.len() - 1].to_string() } else { v.to_string() })
    };
    let s = stem(&v);
    let mut p = Map::new();
    let act = |op: &'static str, p: Map<String, Value>| Ok(What::Act { who: who.into(), op, params: p });
    let after = |words: &[&str]| -> Option<&str> {
        let low = rest.to_lowercase();
        words.iter().find_map(|w| low.strip_prefix(w).filter(|r| r.is_empty() || r.starts_with([' ', '['])).map(|r| rest[rest.len() - r.len()..].trim()))
    };
    let how = manner.as_deref();
    let none = |m: Option<&str>| -> Result<()> { match m { Some(m) => Err(Error::invalid(format!("\"({m})\" has no meaning here"))), None => Ok(()) } };
    match &*s {
        "at" | "@" => {
            // [x, y] facing Name, pose
            let mut out = (None, None, None, None);
            let (first, more) = match rest.find(']') { Some(i) if rest.starts_with('[') => (&rest[..=i], rest[i + 1..].trim_start_matches([',', ' '])), _ => rest.split_once(',').map_or_else(|| rest.find(" facing ").map_or((rest, ""), |i| (&rest[..i], rest[i..].trim())), |x| (x.0.trim(), x.1.trim())) };
            out.0 = Some(target(first, known)?);
            for part in more.replace(" facing ", ", facing ").replace(" sitting on ", ", sitting on ").split(outside_brackets()).map(str::trim).filter(|p| !p.is_empty()) {
                let low = part.to_lowercase();
                if let Some(n) = low.strip_prefix("facing ") {
                    let n = &part[part.len() - n.len()..];
                    out.1 = Some(match n.trim().trim_end_matches(" degrees").parse::<f32>() { Ok(d) => json!(d), Err(_) if n.trim().eq_ignore_ascii_case("camera") || n.trim().eq_ignore_ascii_case("the camera") => json!(0.0), Err(_) => target(n, known)? });
                } else if let Some(n) = ["sitting on ", "seated on ", "sits on "].iter().find_map(|w| low.strip_prefix(w)) {
                    out.2 = target(&part[part.len() - n.len()..], known)?.as_str().map(String::from);
                } else if low == "standing" {
                } else {
                    let n = pose_name(&low).ok_or_else(|| Error::invalid(format!("\"{part}\" is no pose and no `facing Name`; {}", Error::not_found("pose", &low, POSES.iter().map(|p| p.0)))))?;
                    out.3 = Some(n.into());
                }
            }
            none(how)?;
            return Ok(What::Place { who: who.into(), at: out.0, facing: out.1, on: out.2, pose: out.3 });
        }
        "sitting" | "seated" if !rest.is_empty() => return Ok(What::Place { who: who.into(), at: None, facing: None, on: target(after(&["on", "at"]).unwrap_or(rest), known)?.as_str().map(String::from), pose: None }),
        "walk" | "go" | "stroll" | "step" | "come" | "run" | "jog" | "sprint" | "dash" | "rush" | "hurry" | "sneak" | "march" | "limp" | "wander" => {
            let run = matches!(&*s, "run" | "jog" | "sprint" | "dash" | "rush" | "hurry");
            let mut style = match &*s { "jog" => Some("jog"), "sprint" | "dash" => Some("sprint"), "sneak" => Some("sneaky"), "march" => Some("march"), "limp" => Some("old"), _ => None }.map(String::from);
            if let Some(h) = how {
                style = Some(match gait(h, run) { Ok(_) => h.into(), Err(e) => {
                    let near = match mood(h).map(|m| m.words[0]) { Some("happy" | "excited" | "smile" | "laugh") => "happy", Some("sad" | "cry" | "worried") => "sad", Some("tired") => "tired", Some("proud" | "serious" | "angry") => if run { "run" } else { "proud" }, Some("scared") => if run { "panic" } else { "sneaky" }, Some("callOut" | "terrified" | "sobbing") if run => "desperate", _ => return Err(e) };
                    near.into()
                } });
            }
            if let Some(st) = style { p.insert("style".into(), json!(st)); }
            let along = after(&["along"]);
            match along {
                Some(c) => { p.insert("path".into(), target(c, known)?); }
                None => {
                    let away = ["off", "away", "out", "off screen", "away from"].iter().any(|w| rest.eq_ignore_ascii_case(w)) || after(&["away from", "off from"]).is_some();
                    let to = after(&["to", "towards", "toward", "up to", "over to", "into", "onto", "back to", "away to", "off to", "for"]).unwrap_or(rest);
                    if away { p.insert("to".into(), json!("off")); } else if to.is_empty() { return Err(Error::invalid(format!("where to? `{who} {verb} to Name` or `to [x, y]`"))) } else { p.insert("to".into(), target(to, known)?); }
                }
            }
            if let Some(t) = seconds { p.insert("seconds".into(), json!(t)); }
            return act(if run { "act.run" } else { "act.walk" }, p);
        }
        "turn" | "face" => {
            let to = after(&["to face", "to", "towards", "toward"]).unwrap_or(rest);
            let to = match &*to.to_lowercase() { "" => return Err(Error::invalid(format!("which way? `{who} turns to Name`, `turns around`, `turns left`"))), w @ ("around" | "left" | "right" | "away") => json!(w), w => match w.trim_end_matches("degrees").trim().parse::<f32>() { Ok(d) => json!(d), Err(_) => target(to, known)? } };
            p.insert("to".into(), to);
            none(how)?;
            return act("act.turn", p);
        }
        "look" | "glance" | "stare" | "gaze" | "watch" => {
            // "looks sad" is a face
            if let Some(m) = mood(rest) { p.insert("expression".into(), json!(m.words[0])); return act("act.emotion", p) }
            let to = after(&["at", "to", "towards", "toward", "over at", "into"]).unwrap_or(rest);
            if to.is_empty() { return Err(Error::invalid(format!("at what? `{who} looks at Name`, or up, down, left, right, away, ahead, at the camera"))) }
            let t = to.to_lowercase();
            let t = t.trim_start_matches("the ");
            let dir = ["up", "down", "left", "right", "away", "ahead", "camera"].iter().find(|d| **d == t);
            p.insert("at".into(), match dir { Some(d) => json!(d), None => target(to, known)? });
            if let Some(t) = seconds { p.insert("seconds".into(), json!(t)); }
            if s == "glance" { p.entry("seconds").or_insert(json!(1.0)); }
            return act("act.look", p);
        }
        "sit" => {
            let on = after(&["down on", "down at", "on", "at", "in"]).unwrap_or(match after(&["down"]) { Some("") => "ground", Some(x) => x, None => if rest.is_empty() { "ground" } else { rest } });
            let on = if on.to_lowercase().trim_start_matches("the ") == "floor" { json!("ground") } else { target(on, known)? };
            if !on.is_string() { return Err(Error::invalid("one sits on an object: `sits on Bench`, or `sits on the ground`")) }
            p.insert("on".into(), on);
            if let Some(h) = how { p.insert("style".into(), json!(h)); }
            return act("act.sit", p);
        }
        "stand" | "rise" => return act("act.stand", p),
        "get" if after(&["up"]).is_some() => return act("act.stand", p),
        "jump" | "leap" | "hop" => {
            let to = after(&["to", "onto", "on", "over to", "into"]).unwrap_or(rest);
            if !to.is_empty() && !["up", "in the air", "for joy"].contains(&to) { p.insert("to".into(), target(to, known)?); }
            none(how)?;
            return act("act.jump", p);
        }
        "hold" | "take" | "grab" | "pick" | "carry" | "lift" => {
            let mut x = after(&["up", "out"]).unwrap_or(rest);
            for (w, h) in [(" in the left hand", "left"), (" in the right hand", "right"), (" in left hand", "left"), (" in right hand", "right")] {
                if x.to_lowercase().ends_with(w) { x = &x[..x.len() - w.len()]; p.insert("hand".into(), json!(h)); }
            }
            let x = x.strip_suffix(" up").unwrap_or(x);
            if x.is_empty() { return Err(Error::invalid(format!("what? `{who} takes Cup`"))) }
            p.insert("prop".into(), target(x, known)?);
            if let Some(t) = seconds { p.insert("seconds".into(), json!(t)); }
            return act("act.hold", p);
        }
        "drop" | "release" => { p.insert("release".into(), json!(target(rest, known)?)); return act("act.hold", p) }
        "put" if rest.to_lowercase().ends_with(" down") || rest.to_lowercase().starts_with("down ") => {
            let x = after(&["down"]).unwrap_or_else(|| rest[..rest.len() - 5].trim());
            p.insert("release".into(), target(x, known)?);
            return act("act.hold", p);
        }
        "give" | "hand" | "pass" => {
            let to = rest.to_lowercase().rfind(" to ");
            match to {
                Some(i) => {
                    let to = target(&rest[i + 4..], known)?;
                    if cast(to.as_str().unwrap_or(""), known).is_none() { return Err(Error::not_found("character", to.as_str().unwrap_or("?"), known.cast.iter().map(|c| &**c))) }
                    p.insert("to".into(), to);
                    let x = after(&["over"]).map_or(&rest[..i], |x| &x[..x.len().saturating_sub(rest.len() - i)]).trim();
                    if !x.is_empty() && !["it", "this", "that"].contains(&x) { p.insert("prop".into(), target(x, known)?); }
                }
                None => {
                    // gives Ken the watch
                    let (a, b) = split(rest);
                    let Some(c) = cast(a, known) else { return Err(Error::invalid(format!("to whom? `{who} gives Cup to Name`"))) };
                    p.insert("to".into(), json!(c));
                    if !b.is_empty() { p.insert("prop".into(), target(b, known)?); }
                }
            }
            return act("act.give", p);
        }
        "reach" | "touch" | "press" => {
            let x = after(&["for", "to", "out to", "out for", "at"]).unwrap_or(rest);
            p.insert("at".into(), target(x, known)?);
            if let Some(t) = seconds { p.insert("seconds".into(), json!(t)); }
            return act("act.reach", p);
        }
        "feel" | "become" | "seem" | "get" | "look_like" => {
            let Some(m) = mood(rest) else { return Err(Error::not_found("feeling", rest, crate::act::MOODS.iter().map(|m| m.words[0]))) };
            p.insert("expression".into(), json!(m.words[0]));
            return act("act.emotion", p);
        }
        "idle" | "wait" => { if let Some(t) = seconds.or_else(|| time(rest)) { p.insert("seconds".into(), json!(t)); } return act("act.idle", p) }
        "pose" | "strike" => {
            let n = rest.to_lowercase();
            let n = n.trim_end_matches(" pose").trim_start_matches("a ").trim_start_matches("as ").trim_start_matches("like ").trim_start_matches("a ").trim();
            let Some(n) = pose_name(n) else { return Err(Error::not_found("pose", n, POSES.iter().map(|p| p.0))) };
            p.insert("pose".into(), json!(n));
            if let Some(t) = seconds { p.insert("seconds".into(), json!(t)); }
            return act("act.pose", p);
        }
        "say" | "whisper" | "shout" | "ask" | "reply" | "answer" if !rest.is_empty() => {
            let voice = match &*s { "whisper" => Voice::Whisper, "shout" => Voice::Shout, _ => Voice::Normal };
            return Ok(What::Say { who: Some(who.into()), text: unquote(rest.trim_start_matches(':')).into(), audio: None, feeling: how.filter(|h| mood(h).is_some()).map(String::from), to: None, voice });
        }
        "dance" => {
            let n = plain(rest.trim_start_matches("the ").trim_start_matches("a "));
            let n = if n.is_empty() { "step_touch".into() } else { n };
            let g = gesture(&n)?;
            p.insert("gesture".into(), json!(g.name));
            p.insert("seconds".into(), json!(seconds.unwrap_or(4.0)));
            return act("act.gesture", p);
        }
        _ => {}
    }
    // a feeling on its own: "Mira is happy"
    if let Some(m) = mood(verb).filter(|_| rest.is_empty()) && gesture(&s).is_err() {
        p.insert("expression".into(), json!(m.words[0]));
        return act("act.emotion", p);
    }
    // a gesture or a pose by its name: waves at Ken, shakes her head, crosses her arms
    let words: Vec<String> = rest.split_whitespace().map(|w| w.to_lowercase()).collect();
    let near = words.iter().position(|w| ["at", "to", "towards", "toward"].contains(&&**w));
    let plainly: Vec<&str> = words[..near.unwrap_or(words.len())].iter().map(|w| &**w).filter(|w| !FILL.contains(w)).collect();
    let full = [&[&*s][..], &plainly].concat().join("_");
    let known_as = match &*full { "cross_arms" | "fold_arms" => "arms_crossed", "shake_head" => "shake_head", "raise_hand" => "point_up", "put_hands_hips" | "hands_hips" => "hands_on_hips", "cover_face" => "cry", "fall" => "fall", x => x };
    let at = near.map(|i| rest.split_whitespace().skip(i + 1).collect::<Vec<_>>().join(" ")).filter(|x| !x.is_empty());
    let g = gesture(known_as).ok().or_else(|| if plainly.is_empty() || at.is_some() { gesture(&s).ok() } else { None });
    if let Some(g) = g {
        p.insert("gesture".into(), json!(g.name));
        if let Some(a) = at { p.insert("at".into(), target(&a, known)?); }
        if let Some(t) = seconds { p.insert("seconds".into(), json!(t)); }
        if let Some(h) = how {
            match h { "small" | "shyly" | "shy" => p.insert("strength".into(), json!(0.7)), "big" | "wildly" | "happily" | "happy" => p.insert("strength".into(), json!(1.25)), "left" | "right" => p.insert("hand".into(), json!(h)), h => return Err(Error::invalid(format!("\"({h})\" has no meaning here; for a gesture: small, big, left, right"))) };
        }
        return act("act.gesture", p);
    }
    if let Some(n) = pose_name(known_as).or_else(|| pose_name(&s).filter(|_| plainly.is_empty())) {
        p.insert("pose".into(), json!(n));
        if let Some(t) = seconds { p.insert("seconds".into(), json!(t)); }
        return act("act.pose", p);
    }
    const VERBS: &[&str] = &["walks to", "runs to", "turns to", "looks at", "sits on", "stands up", "jumps", "holds", "takes", "gives", "drops", "reaches for", "feels", "poses", "dances", "idles", "says"];
    let all = VERBS.iter().copied().chain(GESTURES.iter().map(|g| g.name).filter(|n| !n.starts_with("talk_")));
    Err(Error::invalid(format!("I do not know how somebody \"{}\". {}", short(body), Error::not_found("action", &v, all))))
}
/// A pose by its name or something near it.
fn pose_name(n: &str) -> Option<&'static str> {
    let k = plain(n.trim());
    let k = match &*k { "kneeling" => "kneel", "crouching" => "crouch", "lying" | "lies" | "lie" => "lie_back", "sleeping" => "sleep", "standing" => "stand", "sitting" => "sit_floor", "shocked" => "shocked", x => x };
    POSES.iter().map(|p| p.0).find(|p| *p == k)
}

/// The words of a shot in any order: size, subjects, angle, side, moves, `over Ken`, `lens 85`, `2s`.
fn shot(l: &str, known: &Known) -> Result<What> {
    let (l, seconds) = timed(l.trim_end_matches('.'));
    let text = l.replace([',', ';', ':'], " ");
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let mut p = Map::new();
    let (mut subjects, mut moves): (Vec<Value>, Vec<String>) = (vec![], vec![]);
    let low = |w: &str| w.to_lowercase();
    let mut partner = false;
    while !words.is_empty() {
        let w = low(words[0]);
        // names first, the longest
        let name = (1..=words.len().min(4)).rev().find_map(|n| {
            let j = words[..n].join(" ");
            cast(&j, known).map(|c| (n, c.clone()))
        });
        if let Some((n, c)) = name {
            if partner { p.insert("with".into(), json!(c)); partner = false } else { subjects.push(json!(c)) }
            words.drain(..n);
            // over Ken's shoulder, through Mira's eyes
            if words.first().is_some_and(|w| ["shoulder", "eyes", "face"].contains(&&*low(w))) { words.remove(0); }
            continue;
        }
        if w == "over" || w == "behind" && words.get(1).is_some_and(|n| cast(n, known).is_some()) {
            p.insert("angle".into(), json!("over_shoulder"));
            partner = true;
            words.remove(0);
            continue;
        }
        if w == "through" || w == "as" && words.get(1).is_some_and(|w| low(w) == "seen") {
            p.insert("angle".into(), json!("pov"));
            partner = true;
            words.remove(0);
            continue;
        }
        if ["lens", "blur", "roll", "amount", "elevation"].contains(&&*w) {
            let v = words.get(1).and_then(|x| x.trim_end_matches("mm").parse::<f32>().ok()).ok_or_else(|| Error::invalid(format!("`{w}` needs a number: `{w} {}`", if w == "lens" { "85" } else { "0.5" })))?;
            p.insert(w, json!(v));
            words.drain(..2);
            continue;
        }
        if w == "box" {
            let v: Vec<f32> = words[1..].iter().map_while(|x| x.trim_matches(['[', ']']).parse().ok()).take(4).collect();
            if v.len() < 4 { return Err(Error::invalid("`box` needs four numbers from 0 to 1, where the subject stands in the picture: `box 0.1 0.2 0.5 1` is left, top, right, bottom")) }
            p.insert("box".into(), json!(v));
            words.drain(..5);
            continue;
        }
        if w.ends_with("mm") && let Ok(v) = w.trim_end_matches("mm").parse::<f32>() { p.insert("lens".into(), json!(v)); words.remove(0); continue }
        // size, angle, move, side: up to four words that belong together
        let hit = (1..=words.len().min(4)).rev().find_map(|n| {
            let j = plain(&words[..n].join("_"));
            let j = j.trim_start_matches("from_").trim_start_matches("the_");
            if j.is_empty() { return None }
            if j == "two" || j == "group" || j == "two_shot" { return Some((n, "group", String::new())) }
            if let Ok(s) = Size::parse(j) { return Some((n, "size", s.name().into())) }
            if let Ok(a) = Angle::parse(j) { return Some((n, "angle", a.name().into())) }
            if let Ok(m) = Move::parse(j).or_else(|e| match j { "pushing_in" | "pushes_in" | "slow_push_in" => Ok(Move::PushIn), "pulling_out" | "pulls_out" => Ok(Move::PullOut), "following" | "follows" => Ok(Move::Follow), "orbiting" => Ok(Move::OrbitRight), _ => Err(e) }) { return Some((n, "move", m.name().into())) }
            matches!(j, "front" | "three_quarter" | "profile" | "side" | "back" | "left" | "right" | "three_quarter_left" | "three_quarter_right" | "profile_left" | "profile_right" | "back_three_quarter" | "front_left" | "front_right").then(|| (n, "side", j.to_string()))
        });
        match hit {
            Some((n, "group", _)) => { words.drain(..n); if subjects.is_empty() && !words.iter().any(|w| cast(w, known).is_some()) { subjects = known.cast.iter().take(2).map(|c| json!(c)).collect() } }
            Some((n, "move", m)) => { if m != "static" || moves.is_empty() { moves.push(m) } words.drain(..n); }
            Some((n, k, v)) => {
                // "medium close" was one word; a second size is what it ends with
                if k == "size" && p.contains_key("size") { p.insert("to_size".into(), json!(v)); } else { p.insert(k.into(), json!(v)); }
                if v == "pov" { partner = words.get(n).is_some_and(|w| low(w) == "of" || cast(w, known).is_some()) && words.iter().filter(|w| cast(w, known).is_some()).count() + subjects.len() > 1 }
                words.drain(..n);
            }
            None if FILL.contains(&&*w) || ["shot", "angle", "we", "see", "view", "while", "moving", "camera", "seen", "from", "exact"].contains(&&*w) => { if w == "exact" { p.insert("exact".into(), json!(true)); } words.remove(0); }
            // anything else that is written like a name is an object
            None if w.starts_with('"') || words[0].starts_with(|c: char| c.is_uppercase()) => {
                let quoted = words[0].starts_with('"');
                let n = if quoted { words.iter().position(|w| w.ends_with('"')).map_or(1, |i| i + 1) } else { 1 };
                subjects.push(json!(unquote(&words[..n].join(" "))));
                words.drain(..n);
            }
            None => {
                let all = Size::NAMES.map(|x| x.0).into_iter().chain(Angle::NAMES.map(|x| x.0)).chain(Move::NAMES.map(|x| x.0)).chain(["front", "profile", "back", "left", "right"]).chain(known.cast.iter().map(|c| &**c));
                return Err(Error::invalid(format!("in a shot {}", Error::not_found("word", words[0], all))));
            }
        }
    }
    if partner { return Err(Error::invalid("over whose shoulder? `SHOT close_up of Mira, over Ken`")) }
    match subjects.len() { 0 => {} 1 => { p.insert("subject".into(), subjects.remove(0)); } _ => { p.insert("subject".into(), json!(subjects)); } }
    match moves.len() { 0 => {} 1 => { p.insert("move".into(), json!(moves[0])); } _ => { p.insert("move".into(), json!(moves)); } }
    Ok(What::Shot { params: p, seconds })
}
