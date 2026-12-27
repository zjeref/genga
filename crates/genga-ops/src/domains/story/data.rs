//! What is kept of a story: in the scene, and as readable files beside the document.

use crate::*;
use genga_anime::manga::{Direction, Panel};
use genga_core::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Map;
use std::path::PathBuf;

pub const KEY: &str = "genga_story";
pub type Json = Map<String, Value>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Story {
    pub title: String,
    /// the story as the user told it
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// of the film: "en", "ja", "hi"
    pub language: String,
    pub size: [u32; 2],
    pub fps: f32,
    /// how long it should become
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f32>,
    /// make the film without stopping for approval
    pub auto: bool,
    /// where its files are: "//" or "//My_story/"
    pub folder: String,
    /// picture of the user -> what it shows
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub pictures: IndexMap<String, String>,
    pub cast: IndexMap<String, Json>,
    pub places: IndexMap<String, Json>,
    pub scenes: Vec<SceneText>,
    /// operators for the whole film
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub setup: Vec<Value>,
    /// more parameters of film.plan: engine, subtitles, music_volume, figures_every
    #[serde(skip_serializing_if = "Json::is_empty")]
    pub film: Json,
    /// how the painted film looks, in words
    #[serde(skip_serializing_if = "String::is_empty")]
    pub look: String,
    #[serde(skip_serializing_if = "is_default")]
    pub direction: Direction,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<Leaf>,
}
impl Default for Story {
    fn default() -> Self {
        Story { title: String::new(), text: String::new(), language: "en".into(), size: [1280, 720], fps: 24.0, seconds: None, auto: false, folder: "//".into(), pictures: IndexMap::new(), cast: IndexMap::new(), places: IndexMap::new(), scenes: vec![], setup: vec![], film: Map::new(), look: String::new(), direction: Direction::Rtl, pages: vec![] }
    }
}
fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
/// One scene of the film: lines of a film script without the SCENE line.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SceneText {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub place: String,
    pub script: Vec<String>,
}
/// One page of a manga.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Leaf {
    /// picture of the page
    pub file: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub double: bool,
    pub panels: Vec<Drawn>,
}
/// One panel, and what the agent read in it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Drawn {
    #[serde(flatten)]
    pub panel: Panel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<Reading>,
}
/// What is in a panel, as far as a picture can tell.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Reading {
    /// a new scene of the film begins here, with this name
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    /// where it plays; as before when left out
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// who is seen, the most important one first: ["Mira", "Ken"], or with the box around each in the panel, 0 to 1 from the top left: {"Mira": [0.1, 0.05, 0.6, 1]}
    #[serde(skip_serializing_if = "Who::is_empty")]
    pub who: Who,
    /// "close_up", "wide" ...; default: from the box
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    /// "low", "high", "dutch", "profile left", "over Ken" ...
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angle: Option<String>,
    /// what is said, bubble by bubble in reading order, word for word
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub says: Vec<Bubble>,
    /// what happens, as lines of a film script: ["Mira runs to Ken", "Ken looks away"]; it comes before what is said
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub does: Vec<String>,
    /// where people are when this scene begins: ["Mira at [-2, 0] facing Ken"]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub starts: Vec<String>,
    /// what the lines behind the figures mean: "speed_lines", "impact_frame", "flash", "shake", "zoom_blur"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    /// what the drawn sound words stand for: "rain", or a file
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// default: from the size of the panel and what is said
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f32>,
    /// not in the film, and why: "title page"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "expected names like [\"Mira\"], or names with boxes like {\"Mira\": [0.1, 0, 0.6, 1]}")]
pub enum Who {
    Names(Vec<String>),
    Boxes(#[schemars(with = "std::collections::BTreeMap<String, [f32; 4]>")] IndexMap<String, [f32; 4]>),
}
impl Default for Who {
    fn default() -> Self {
        Who::Names(vec![])
    }
}
impl Who {
    fn is_empty(&self) -> bool {
        self.names().is_empty()
    }
    pub fn names(&self) -> Vec<String> {
        match self { Who::Names(v) => v.clone(), Who::Boxes(m) => m.keys().cloned().collect() }
    }
    pub fn area(&self, n: &str) -> Option<[f32; 4]> {
        match self { Who::Boxes(m) => m.get(n).copied(), _ => None }
    }
}
/// One bubble or box of text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Bubble {
    /// a name of the cast, or NARRATOR for a box of text
    pub who: String,
    pub text: String,
    /// a feeling: "worried", "furious"; also "whispering", "shouting", "off" (heard, not seen), "thought"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub how: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// The story of this document.
pub fn get(s: &Session) -> Result<Story> {
    find(s)?.ok_or_else(|| Error::invalid("there is no story in this document yet: story.new begins one, manga.open reads the pages of a manga"))
}
pub fn find(s: &Session) -> Result<Option<Story>> {
    let Some(v) = s.doc.scene.props.get(KEY) else { return Ok(None) };
    serde_json::from_value(v.clone()).map(Some).map_err(|e| Error::other(format!("the story in this document cannot be read: {e}")))
}
/// Keep it in the document, and as story.json and script.txt beside it.
pub fn put(s: &mut Session, t: &Story) -> Result<()> {
    s.doc.scene_mut().props.insert(KEY.into(), serde_json::to_value(t).map_err(|e| Error::other(e.to_string()))?);
    let dir = s.doc.resolve_path(&t.folder);
    std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
    for (name, text) in [("story.json", serde_json::to_string_pretty(t).unwrap_or_default()), ("script.txt", script(t))] {
        let p = dir.join(name);
        if std::fs::read_to_string(&p).is_ok_and(|old| old == text) { continue }
        std::fs::write(&p, text).map_err(|e| Error::io(&p, e))?;
    }
    Ok(())
}
/// The whole script as film.plan takes it. The name of a scene is the "ref" of its SCENE line.
pub fn script(t: &Story) -> String {
    t.scenes.iter().map(|x| format!("{}\n{}\n\n", head(x), x.script.join("\n"))).collect()
}
pub fn head(x: &SceneText) -> String {
    let place = if x.place.contains([',', '-']) { format!("\"{}\"", x.place) } else { x.place.clone() };
    format!("SCENE {place} {}", json!({ "ref": x.name })).replace("  ", " ")
}
/// Scenes out of a whole script.
pub fn scenes_of(text: &str) -> Vec<SceneText> {
    let mut v: Vec<SceneText> = vec![];
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let first = l.split_whitespace().next().unwrap_or("");
        if ["scene", "int.", "ext."].contains(&&*first.to_lowercase()) {
            let rest = l[first.len()..].trim();
            let (rest, note) = rest.find('{').and_then(|i| Some((&rest[..i], serde_json::from_str::<Json>(&rest[i..]).ok()?))).unwrap_or((rest, Map::new()));
            let place = rest.trim().trim_matches('"').to_string();
            let free = |n: &String| !v.iter().any(|s| s.name.eq_ignore_ascii_case(n));
            let name = note.get("ref").and_then(|r| r.as_str()).map(String::from).filter(free).unwrap_or_else(|| {
                let base = if place.is_empty() { format!("Scene {}", v.len() + 1) } else { place.clone() };
                (1..).map(|i| if i == 1 { base.clone() } else { format!("{base} {i}") }).find(free).unwrap()
            });
            v.push(SceneText { name, place, script: vec![] });
            continue;
        }
        if v.is_empty() { v.push(SceneText { name: "Scene 1".into(), ..Default::default() }) }
        v.last_mut().unwrap().script.push(l.into());
    }
    v
}

/// A name that can be a file.
pub fn slug(t: &str) -> String {
    let s: String = t.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { ' ' }).collect();
    let s: String = s.split_whitespace().collect::<Vec<_>>().join("_").chars().take(60).collect();
    if s.is_empty() { "story".into() } else { s }
}
/// The folder of a new story: beside a document that is saved, otherwise a new one named like the story, in
/// which the document is saved too, so that everything stays together.
pub fn house(s: &mut Session, title: &str) -> Result<String> {
    let n = slug(title);
    if s.doc.path.is_some() { return Ok(format!("//{n}/")) }
    let dir = (1..).map(|i| PathBuf::from(if i == 1 { n.clone() } else { format!("{n}_{i}") })).find(|p| !p.exists()).unwrap();
    std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
    let file = std::path::absolute(dir.join(format!("{n}.genga"))).map_err(|e| Error::io(&dir, e))?;
    s.sub("file.save", json!({ "path": file }))?;
    s.note(format!("the document is now {}; everything of the story is in this folder", file.display()));
    Ok("//".into())
}
/// A file of the user the way it is kept: relative to the document when it lies beside it.
pub fn kept(s: &Session, f: &str) -> Result<String> {
    let none = || Error::invalid(format!("there is no file {f}"));
    if f.starts_with("//") { return if s.doc.resolve_path(f).exists() { Ok(f.into()) } else { Err(none()) } }
    let home = f.strip_prefix("~/").and_then(|r| Some(PathBuf::from(std::env::var_os("HOME")?).join(r)));
    let p = [home.unwrap_or_else(|| s.doc.resolve_path(f)), PathBuf::from(f)].into_iter().find(|p| p.exists()).ok_or_else(none)?;
    let p = std::path::absolute(&p).unwrap_or(p);
    let base = std::path::absolute(s.doc.resolve_path("//")).unwrap_or_default();
    Ok(match p.strip_prefix(&base) { Ok(r) if s.doc.path.is_some() => format!("//{}", r.display()), _ => p.to_string_lossy().into_owned() })
}

impl Story {
    /// "p3.5", "3.5", "page 3 panel 5" -> page and panel, counted from 0
    pub fn panel(&self, id: &str) -> Result<(usize, usize)> {
        let n: Vec<usize> = id.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect();
        let [p, k] = n[..] else { return Err(Error::invalid(format!("\"{id}\" is no panel; panels are named like \"p3.5\": page 3, panel 5"))) };
        let Some(page) = p.checked_sub(1).and_then(|p| self.pages.get(p)) else { return Err(Error::invalid(format!("there is no page {p}; {}", if self.pages.is_empty() { "manga.open reads pages".into() } else { format!("there are {}", self.pages.len()) }))) };
        if k == 0 || k > page.panels.len() { return Err(Error::invalid(format!("page {p} has {} panels, there is no {id}", page.panels.len()))) }
        Ok((p - 1, k - 1))
    }
    pub fn person(&self, n: &str) -> Option<&String> {
        self.cast.keys().find(|k| k.eq_ignore_ascii_case(n))
    }
}
pub fn id(p: usize, k: usize) -> String {
    format!("p{}.{}", p + 1, k + 1)
}
