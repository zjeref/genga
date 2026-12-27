//! `asset.move`: finished clips for whatever a thing can move. The movement itself is made in `genga_anime::game`.

use super::num;
use crate::*;
use genga_anime::{game::{self, *}, motion::{Figure, find, lay_quietly}};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

pub(crate) fn register(r: &mut Registry) {
    r.op("asset.move", moves);
}

/// Finished movements for games: named clips for whatever a thing can move, a skeleton, a lid or wheels. Looping clips close exactly; every clip knows when a foot comes down and when a blow lands. file.export and asset.export write each clip under its name.
///
/// Without `moves` it makes the usual set for its kind. Moves of your own are written as keys, see the guide "assets".
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Moves {
    /// the thing: its mesh or its skeleton; can be left out when there is only one
    object: Option<String>,
    /// names such as "walk", "attack", or moves of your own: {"name": "smash", "keys": ".3~ sword_high ; .1< slash !hit ; .4~ ."}
    moves: Option<Vec<Ask>>,
    /// how it moves, for people: "neutral", "goblin", "heavy", "sneaky", "proud", "tired", "funny", "happy", "sad", "old", "zombie", "robot", "child", "graceful". Without it: neutral, or what its name says (goblin, troll, zombie, robot ..)
    style: Option<String>,
    /// true (default): it stays on its place and the game moves it, at the speed that the answer gives. false: besides, for every move that goes somewhere, a second clip such as "walk_root" that carries it along on its root bone. A single one: ask for the move "walk_root"
    in_place: Option<bool>,
    /// pictures a second, default as the scene
    fps: Option<f32>,
    /// what it fights with: "none", "one_hand", "two_hands"; without it: by what hangs on its hand
    weapon: Option<String>,
    /// "human", "beast", "bird", "openable", "vehicle", "machine", "plant", "other"; without it: by its bones and parts
    kind: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum Ask {
    Name(String),
    Own(Own),
}
/// A move of your own, or one of the library with changes.
#[derive(Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
struct Own {
    /// what the clip is called
    name: Option<String>,
    /// a move of the library to take
    r#move: Option<String>,
    /// poses and times, see the guide "assets"
    keys: Option<String>,
    /// what happens, for people who read it
    words: Option<String>,
    /// the pose it begins with; without it: as it stands
    from: Option<String>,
    /// goes round and round: the last key has to lead back to the first
    r#loop: Option<bool>,
    /// how long it takes
    seconds: Option<f32>,
    style: Option<String>,
}

/// What has the clips: a skeleton, or a body with parts that move on it.
enum Owner {
    Rig(String),
    Body(String),
}
fn owner(s: &Session, name: Option<&str>) -> Result<Owner> {
    if let Some(n) = name {
        s.doc.object(n)?;
        if let Ok(r) = find(&s.doc, n) { return Ok(Owner::Rig(r)) }
        return things::Thing::new(&s.doc, n, 24.0).map(|t| Owner::Body(t.body)).map_err(|_| Error::invalid(format!("\"{n}\" has no skeleton and no part that can move: asset.rig {{\"object\": \"{n}\"}} makes them")));
    }
    let rigs: Vec<&String> = s.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|(n, _)| n).collect();
    let bodies: Vec<&String> = s.doc.objects.iter().filter(|(_, o)| o.parent.is_none() && matches!(o.data, ObjectData::Mesh(_) | ObjectData::Empty)).filter(|(n, _)| things::Thing::new(&s.doc, n, 24.0).is_ok()).map(|(n, _)| n).collect();
    match (&rigs[..], &bodies[..]) {
        ([one], []) => Ok(Owner::Rig(one.to_string())),
        ([], [one]) => Ok(Owner::Body(one.to_string())),
        ([], []) => Err(Error::invalid("nothing here has a skeleton or a part that can move yet: asset.rig makes them for a model")),
        _ => Err(Error::invalid(format!("which thing? Pass `object`: {}", rigs.iter().chain(&bodies).map(|r| &***r).collect::<Vec<_>>().join(", ")))),
    }
}

fn moves(s: &mut Session, p: Moves) -> Result<Value> {
    let who = owner(s, p.object.as_deref())?;
    if let Some(fps) = p.fps {
        if !(4.0..=240.0).contains(&fps) { return Err(Error::invalid(format!("`fps` is 4 to 240, not {fps}"))) }
        if fps != s.doc.scene.fps {
            if !s.doc.actions.is_empty() { return Err(Error::invalid(format!("the scene runs at {} pictures a second and its clips would change their speed; leave `fps` out, or change it for all of them with scene.set", s.doc.scene.fps))) }
            s.doc.scene_mut().fps = fps;
        }
    } else if s.doc.actions.is_empty() && s.doc.scene.fps == Scene::default().fps {
        // a run of a small creature is over in ten pictures at 24
        s.doc.scene_mut().fps = 30.0;
    }
    let fps = s.doc.scene.fps;
    let in_place = p.in_place.unwrap_or(true);
    let rig = match who { Owner::Rig(r) => r, Owner::Body(b) => return on_parts(s, p, &b, fps, in_place) };
    let ObjectData::Armature(data) = &s.doc.object(&rig)?.data else { unreachable!() };
    let kind = match &p.kind { Some(k) => AssetKind::named(k)?, None => AssetKind::of(&s.doc, &rig, &**s.doc.armature(data)?)? };
    let usual = |v: &[&str]| v.iter().map(|n| Ask::Name(n.to_string())).collect::<Vec<_>>();
    let mut out = vec![];
    let mut notes: Vec<String> = vec![];
    let mut manner = None;
    let tree;
    match kind {
        AssetKind::Human => {
            let held = match p.weapon.as_deref() { Some("none") => None, w => {
                let f = Figure::new(&s.doc, &rig)?;
                let mut h = Held::find(&s.doc, &f);
                match (w, &mut h) {
                    (None, _) => {}
                    (Some(w @ ("one_hand" | "two_hands")), Some(h)) => h.both = w == "two_hands",
                    (Some("one_hand" | "two_hands"), None) => return Err(Error::invalid(format!("\"{rig}\" holds nothing: object.parent {{\"objects\": \"<weapon>\", \"parent\": \"{rig}\", \"bone\": \"RightHand\"}} puts something into its hand"))),
                    (Some(w), _) => return Err(Error::not_found("weapon", w, ["none", "one_hand", "two_hands"])),
                }
                h
            } };
            // a goblin moves like one when nothing else is said
            let look = match &p.style { Some(s) => people::style(s)?, None => people::style_of([Some(&*rig), p.object.as_deref()].into_iter().flatten()) };
            manner = Some(look.name);
            let one = people::Person::new(&s.doc, &rig, look, held, fps)?;
            notes.extend(one.faults());
            for a in p.moves.unwrap_or_else(|| usual(&["idle", "walk", "run", "jump", "attack", "hit", "die"])) {
                let o = match a { Ask::Name(n) => Own { r#move: Some(n), ..Default::default() }, Ask::Own(o) => o };
                let own;
                let who = match &o.style { Some(st) => { own = people::Person::new(&s.doc, &rig, people::style(st)?, one.held.clone(), fps)?; &own } None => &one };
                out.extend(ask(o, fps, |n| who.make(n), |n, k, r, f| who.written(n, k, r, f, 1.0))?);
            }
            tree = one.tree;
        }
        AssetKind::Beast | AssetKind::Bird => {
            if let Some(st) = &p.style { notes.push(format!("style \"{st}\" is for people; a {} has one way to move", kind.name())) }
            let one = beasts::Beast::new(&s.doc, &rig, fps)?;
            for a in p.moves.unwrap_or_else(|| usual(if kind == AssetKind::Bird { &["idle", "walk", "hop", "flap", "glide", "hit", "die"] } else if one.winged() { &["idle", "walk", "run", "take_off", "flap", "glide", "land", "attack", "hit", "die"] } else { &["idle", "walk", "trot", "run", "attack", "hit", "die"] })) {
                let o = match a { Ask::Name(n) => Own { r#move: Some(n), ..Default::default() }, Ask::Own(o) => o };
                out.extend(ask(o, fps, |n| one.make(n), |n, k, r, f| one.written(n, k, r, f))?);
            }
            tree = one.tree;
        }
        AssetKind::Plant | AssetKind::Other => {
            if let Some(st) = &p.style { notes.push(format!("style \"{st}\" is for people")) }
            let one = others::Other::new(&s.doc, &rig, kind, fps)?;
            for a in p.moves.unwrap_or_else(|| one.names().iter().map(|n| Ask::Name(n.0.into())).collect()) {
                let o = match a { Ask::Name(n) => Own { r#move: Some(n), ..Default::default() }, Ask::Own(o) => o };
                out.extend(ask(o, fps, |n| one.make(n), |_, _, _, _| Err(Error::invalid(format!("moves in `keys` are for people, beasts and birds; \"{rig}\" has {}", one.names().iter().map(|n| n.0).collect::<Vec<_>>().join(", ")))))?);
            }
            tree = one.tree;
        }
        k => return Err(Error::invalid(format!("\"{rig}\" has a skeleton, but its kind \"{}\" moves by parts of its own; without a skeleton asset.rig cuts them off", k.name()))),
    }
    let mut clips = vec![];
    let face = faces::find_face(&s.doc, &rig);
    let mut book = s.doc.object(&rig)?.props.get("moves").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let start = 1.0;
    for (t, root) in out {
        let way = t.way() * tree.scale;
        let travels = way.length() > 1e-3 || t.frames.iter().any(|f| f.yaw != 0.0);
        if root && !travels { notes.push(format!("\"{}\" goes nowhere, so there is no \"{0}_root\"", t.name)) }
        let kinds: &[bool] = match (root, in_place, travels) { (_, _, false) => &[false], (true, _, true) => &[true], (false, true, true) => &[false], (false, false, true) => &[false, true] };
        for &root in kinds {
            let name = if root { format!("{}_root", t.name) } else { t.name.clone() };
            let mut action = game::write(&mut s.doc, &tree, &t, start, !root)?;
            let mut actions = vec![format!("{rig} {name}")];
            match &face {
                Some(faces::Where::Rig) => action.fcurves.extend(faces::write_face(&t, fps, start, "expressions", &|e| tree.armature.expressions.contains_key(e))),
                Some(faces::Where::Mesh(m)) => {
                    let have = s.doc.mesh_of(m).map(|m| m.shape_keys.iter().map(|k| k.name.clone()).collect::<Vec<_>>()).unwrap_or_default();
                    let own = Action { fcurves: faces::write_face(&t, fps, start, "shape_keys", &|e| have.iter().any(|h| h == e)), ..Default::default() };
                    lay_quietly(&mut s.doc, m, &name, own)?;
                    actions.push(format!("{m} {name}"));
                }
                None => {}
            }
            lay_quietly(&mut s.doc, &rig, &name, action)?;
            let mut c = entry(&name, actions, t.frames.len() - 1, t.loops, root, way, &t.marks, fps);
            let turn = (t.frames.last().unwrap().yaw - t.frames[0].yaw).to_degrees();
            if turn.abs() > 0.5 { c["turn"] = num(turn) }
            book.insert(name, c.clone());
            clips.push(c);
        }
        notes.extend(t.notes.iter().map(|x| format!("{}: {x}", t.name)));
    }
    let props = &mut s.doc.object_mut(&rig)?.props;
    props.insert("moves".into(), Value::Object(book));
    // the export names the bones by it
    props.entry("asset_kind").or_insert_with(|| json!(kind.name()));
    let mut v = json!({ "object": rig, "kind": kind.name(), "fps": fps, "moves": clips });
    if let Some(s) = manner { v["style"] = json!(s) }
    if !notes.is_empty() { v["notes"] = json!(notes) }
    Ok(v)
}

/// What the answer and the property `moves` say about a clip. `way` in metres: left, back, up.
#[allow(clippy::too_many_arguments)]
fn entry(name: &str, actions: Vec<String>, n: usize, loops: bool, root: bool, way: Vec3, marks: &[Beat], fps: f32) -> Value {
    let time = |f: f32| num(f / fps);
    let mut c = json!({ "name": name, "action": actions[0], "frames": [1, 1 + n], "loop": loops, "seconds": time(n as f32) });
    if actions.len() > 1 { c["actions"] = json!(actions) }
    if root { c["root"] = json!(true) }
    if loops && way.length() > 1e-3 { c["speed"] = num(way.length() / (n as f32 / fps)) }
    if way.length() > 1e-3 { c["way"] = json!([num(way.x), num(-way.y), num(way.z)]) }
    if !marks.is_empty() { c["marks"] = marks.iter().map(|m| json!({ "what": m.what, "at": time(m.at) })).collect() }
    c
}

/// Lids, wheels, rotors: every part has its own action, all under the name of the clip.
fn on_parts(s: &mut Session, p: Moves, body: &str, fps: f32, in_place: bool) -> Result<Value> {
    let thing = things::Thing::new(&s.doc, body, fps)?;
    let said = s.doc.object(body)?.props.get("asset_kind").and_then(|v| v.as_str()).map(String::from);
    let kind = match p.kind.as_ref().or(said.as_ref()) { Some(k) => AssetKind::named(k)?, None => thing.kind() };
    let names = things::names(kind);
    if names.is_empty() { return Err(Error::invalid(format!("\"{body}\" is said to be of the kind \"{}\", but it has no skeleton: asset.rig makes one", kind.name()))) }
    let mut notes: Vec<String> = vec![];
    if let Some(st) = &p.style { notes.push(format!("style \"{st}\" is for people")) }
    let mut book = s.doc.object(body)?.props.get("moves").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let mut clips = vec![];
    let usual: Vec<Ask> = names.iter().filter(|n| !matches!(n.0, "locked" | "idle" | "brake") && (thing.parts.iter().any(|p| p.steer) || !n.0.starts_with("steer") && !n.0.starts_with("drive_"))).map(|n| Ask::Name(n.0.into())).collect();
    for a in p.moves.unwrap_or(usual) {
        let o = match a { Ask::Name(n) => Own { r#move: Some(n), ..Default::default() }, Ask::Own(o) => o };
        if o.keys.is_some() { return Err(Error::invalid(format!("moves in `keys` are for bodies with a skeleton; \"{body}\" has {}. Key its parts with anim.insert, or change a move of the library with `seconds`", names.iter().map(|n| n.0).collect::<Vec<_>>().join(", ")))) }
        let asked = o.r#move.as_ref().or(o.name.as_ref()).ok_or_else(|| Error::invalid("a move is a name like \"open\", or {\"name\": .., \"move\": ..}"))?;
        let (plain, root) = asked.strip_suffix("_root").map_or((&**asked, false), |n| (n, true));
        if let Some(sec) = o.seconds.filter(|s| !(0.05..=60.0).contains(s)) { return Err(Error::invalid(format!("`seconds` is 0.05 to 60, not {sec}"))) }
        let made = thing.make(kind, plain, o.seconds)?;
        let single = made.len() == 1;
        for c in made {
            let last = c.shots.last().unwrap();
            let travels = last.at.length() > 1e-3;
            let kinds: &[bool] = match (root, in_place, travels) { (_, _, false) => &[false], (true, _, true) => &[true], (false, true, true) => &[false], _ => &[false, true] };
            for &root in kinds {
                let base = o.name.as_deref().filter(|_| single).map_or(&*c.name, |n| n.strip_suffix("_root").unwrap_or(n));
                let name = if root { format!("{base}_root") } else { base.to_string() };
                let mut actions = vec![];
                for (object, action) in thing.write(&mut s.doc, &c, 1.0, root)? {
                    lay_quietly(&mut s.doc, &object, &name, action)?;
                    actions.push(format!("{object} {name}"));
                }
                let e = entry(&name, actions, c.shots.len() - 1, c.loops, root, last.at, &c.marks, fps);
                book.insert(name, e.clone());
                clips.push(e);
            }
        }
    }
    s.doc.object_mut(body)?.props.insert("moves".into(), Value::Object(book));
    let mut v = json!({ "object": body, "kind": kind.name(), "fps": fps, "moves": clips });
    if !notes.is_empty() { v["notes"] = json!(notes) }
    Ok(v)
}

/// The takes for one wish.
fn ask(mut o: Own, fps: f32, library: impl Fn(&str) -> Result<Vec<Take>>, written: impl Fn(&str, &str, bool, Option<&str>) -> Result<Take>) -> Result<Vec<(Take, bool)>> {
    // "walk_root" is the walk that goes on its way
    let mut root = false;
    for n in [&mut o.name, &mut o.r#move].into_iter().flatten() { if let Some(plain) = n.strip_suffix("_root") { (root, *n) = (true, plain.to_string()) } }
    let mut out = match (&o.keys, &o.r#move) {
        (Some(k), _) => {
            let name = o.name.as_deref().ok_or_else(|| Error::invalid("a move of your own needs a `name`"))?;
            vec![written(name, k, o.r#loop.unwrap_or(false), o.from.as_deref())?]
        }
        (None, Some(m)) => library(m)?,
        (None, None) => {
            let n = o.name.as_deref().ok_or_else(|| Error::invalid("a move is a name like \"walk\", or {\"name\": .., \"keys\": ..}"))?;
            library(n).map_err(|e| if o.words.is_some() {
                Error::invalid(format!("the move \"{n}\" has `words` but no `keys`: nothing here turns sentences into movement, you write it down as poses and times. Like this: {{\"name\": \"{n}\", \"keys\": \".35~ sword_high mv:0,-.08,-.1 ; .12< slash !hit ; .3= ; .4~ .\"}}; the guide \"assets\" explains it"))
            } else { e })?
        }
    };
    if let (Some(n), [one]) = (&o.name, &mut out[..]) { one.name = n.clone() }
    if let Some(sec) = o.seconds {
        if !(0.05..=60.0).contains(&sec) { return Err(Error::invalid(format!("`seconds` is 0.05 to 60, not {sec}"))) }
        // a group shares the time as its parts do
        let all: usize = out.iter().map(|t| t.frames.len() - 1).sum();
        for t in &mut out { let n = t.frames.len() - 1; t.in_frames((sec * fps * n as f32 / all.max(1) as f32).round() as usize) }
    }
    Ok(out.into_iter().map(|t| (t, root)).collect())
}
