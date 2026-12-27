//! Characters made from a description: figure, face, hair and clothes in one call.

use crate::{
    domains::{file::select, num},
    *,
};
use genga_anime::character::{self, presets, spec::*, words};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// The parts of a description, flattened into the operators.
#[derive(Clone, Default, Deserialize, JsonSchema)]
struct About {
    /// "anime" (default), "chibi", "cartoon", "semi_real"
    #[schemars(with = "Option<Style>")]
    style: Option<Value>,
    #[schemars(with = "Option<Gender>")]
    gender: Option<Value>,
    /// years, 3 .. 110: children are smaller with larger heads, old people get lines
    age: Option<f32>,
    /// metres
    height: Option<f32>,
    /// how many heads tall: anime 6 to 7.5, chibi 2.5 to 3
    heads: Option<f32>,
    /// -1 slim .. 0 .. 1.5 heavy
    build: Option<f32>,
    /// 0 .. 1
    muscle: Option<f32>,
    /// "porcelain", "fair", "light", "tan", "olive", "brown", "dark", "deep" or a colour
    skin: Option<String>,
    #[schemars(with = "Option<FaceSpec>")]
    face: Option<Value>,
    #[schemars(with = "Option<EyeSpec>")]
    eyes: Option<Value>,
    #[schemars(with = "Option<HairSpec>")]
    hair: Option<Value>,
    #[schemars(with = "Option<OutfitSpec>")]
    outfit: Option<Value>,
    /// replaces the ones of the outfit
    #[schemars(with = "Option<Vec<Piece<Accessory>>>")]
    accessories: Option<Value>,
    /// fills in everything that is not said: another number, another person
    seed: Option<u64>,
    /// a light figure for games with at most this many triangles (12000 to 15000 is usual): two meshes, one material with one picture, bones as in Godot's human skeleton, at most 4 per vertex, 17 expressions. Without it the full figure for pictures
    faces: Option<u32>,
}
impl About {
    fn value(&self) -> Value {
        let mut v = json!({});
        let words = |v: &Option<Value>| v.clone().unwrap_or(Value::Null);
        for (k, x) in [
            ("style", words(&self.style)), ("gender", words(&self.gender)), ("age", json!(self.age)), ("height", json!(self.height)), ("heads", json!(self.heads)), ("build", json!(self.build)), ("muscle", json!(self.muscle)), ("skin", json!(self.skin)),
            ("face", words(&self.face)), ("eyes", words(&self.eyes)), ("hair", words(&self.hair)), ("outfit", words(&self.outfit)), ("accessories", words(&self.accessories)), ("seed", json!(self.seed)), ("faces", json!(self.faces)),
        ] {
            if !x.is_null() {
                v[k] = x;
            }
        }
        words::unfold(&mut v).expect("an object");
        v
    }
}
fn start(preset: Option<&str>) -> Result<Value> {
    let Some(p) = preset else { return Ok(json!({})) };
    let all = presets::cast();
    all.get(p).cloned().ok_or_else(|| Error::not_found("character preset", p, all.keys().copied()))
}
fn report(m: &character::Made) -> Value {
    json!({ "name": m.name, "objects": m.objects, "height": num(m.height), "faces": m.faces })
}
/// The character meant by `name`: itself, one of its parts, or the only one there is.
fn which(s: &Session, name: Option<&str>) -> Result<String> {
    let all = character::all(&s.doc);
    let of = |n: &str| if all.iter().any(|a| a == n) { Some(n.to_string()) } else { s.doc.object(n).ok().and_then(|o| o.parent.clone()).filter(|p| all.contains(p)) };
    if let Some(n) = name {
        return of(n).ok_or_else(|| Error::not_found("character", n, all.iter().map(|a| &**a)));
    }
    let chosen = s.doc.selection.active.as_deref().and_then(of);
    match (&chosen, &all[..]) {
        (Some(c), _) => Ok(c.clone()),
        (None, [one]) => Ok(one.clone()),
        (None, []) => Err(Error::invalid("there is no character; make one with character.create")),
        _ => Err(Error::invalid(format!("which character? {}", all.join(", ")))),
    }
}

/// Make a character: a full figure with skeleton, face shapes, hair and clothes, ready for pose.set and acting.
///
/// Say only what matters: `{"name": "Aiko", "age": 16, "hair": {"style": "twin_tails", "color": "#e88fb0"}, "outfit": "school_sailor"}`. `seed` invents the rest, so a crowd is one call per number. It stands with its feet at `location` and looks to -Y. Words: see character.presets.
#[derive(Deserialize, JsonSchema)]
struct Create {
    /// also the name of its armature; its meshes are "<name> Body", "<name> Face"...
    name: Option<String>,
    /// start from a finished character of character.presets
    preset: Option<String>,
    #[serde(flatten)]
    about: About,
    /// where its feet stand
    location: Option<Xyz>,
    /// degrees around Z: 0 looks to -Y, 90 to +X
    facing: Option<f32>,
}
fn create(s: &mut Session, p: Create) -> Result<Value> {
    let mut v = start(p.preset.as_deref())?;
    merge(&mut v, &p.about.value());
    let spec = words::read(v)?;
    let name = p.name.clone().or(p.preset.as_deref().map(title)).unwrap_or("Character".into());
    let m = character::create(&mut s.doc, &name, &spec)?;
    let at = p.location.map_or(s.doc.scene.cursor_location, |l| l.0);
    let o = s.doc.object_mut(&m.name)?;
    o.location = at;
    o.rotation_euler.z = p.facing.unwrap_or(0.0).to_radians();
    select(s, std::slice::from_ref(&m.name));
    Ok(report(&m))
}
fn title(s: &str) -> String {
    s.split('_').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ")
}

/// Change a character: only what is given changes, the rest of its description stays. Pose, place and animation stay too.
///
/// `{"character": "Aiko", "hair": {"color": "#3a4f9c"}, "age": 25}`. `null` inside face, eyes, hair or outfit forgets a value.
#[derive(Deserialize, JsonSchema)]
struct Set {
    /// name of the character (its armature)
    character: Option<String>,
    #[serde(flatten)]
    about: About,
}
fn set(s: &mut Session, p: Set) -> Result<Value> {
    let n = which(s, p.character.as_deref())?;
    change(s, &n, p.about.value())
}
fn change(s: &mut Session, n: &str, by: Value) -> Result<Value> {
    let mut v = serde_json::to_value(character::spec_of(&s.doc, n)?)?;
    // a whole new set of clothes does not keep single pieces of the old one
    if by["outfit"].get("preset").is_some() && by["outfit"].as_object().is_some_and(|o| o.len() == 1) {
        v["outfit"] = json!({});
        v.as_object_mut().unwrap().remove("accessories");
    }
    merge(&mut v, &by);
    let spec = words::read(v)?;
    let m = character::update(&mut s.doc, n, &spec)?;
    select(s, std::slice::from_ref(&m.name));
    Ok(report(&m))
}

/// Dress a character: a finished set by name, single pieces, or both.
///
/// `{"outfit": "school_blazer"}`, `{"top": {"type": "hoodie", "color": "#e8b23c"}, "shoes": "boots"}`. Pieces take type, color, color2, print, length, fit, sleeves.
#[derive(Deserialize, JsonSchema)]
struct Dress {
    character: Option<String>,
    /// name of a set, see character.presets
    outfit: Option<String>,
    #[schemars(with = "Option<Piece<Top>>")]
    top: Option<Value>,
    #[schemars(with = "Option<Piece<Bottom>>")]
    bottom: Option<Value>,
    /// jacket, coat... "none" takes it off
    #[schemars(with = "Option<Piece<Over>>")]
    over: Option<Value>,
    #[schemars(with = "Option<Piece<Shoes>>")]
    shoes: Option<Value>,
    #[schemars(with = "Option<Piece<Socks>>")]
    socks: Option<Value>,
    /// glasses, neck_tie, school_bag...: the whole list, [] takes them off
    #[schemars(with = "Option<Vec<Piece<Accessory>>>")]
    accessories: Option<Value>,
}
fn outfit(s: &mut Session, p: Dress) -> Result<Value> {
    let n = which(s, p.character.as_deref())?;
    let mut o = json!({});
    for (k, v) in [("preset", p.outfit.map(Value::String)), ("top", p.top), ("bottom", p.bottom), ("over", p.over), ("shoes", p.shoes), ("socks", p.socks)] {
        if let Some(v) = v {
            o[k] = v;
        }
    }
    let mut by = json!({ "outfit": o });
    if let Some(a) = p.accessories {
        by["accessories"] = a;
    }
    change(s, &n, by)
}

/// Give a character another haircut.
#[derive(Deserialize, JsonSchema)]
struct Cut {
    character: Option<String>,
    #[serde(flatten)]
    hair: HairSpec,
}
fn hair(s: &mut Session, p: Cut) -> Result<Value> {
    let n = which(s, p.character.as_deref())?;
    change(s, &n, json!({ "hair": serde_json::to_value(p.hair)? }))
}

/// Set the face: how strongly each expression shows. Works for every figure with expressions, imported ones too.
///
/// `{"expressions": {"happy": 1, "blink": 0.3}}`; `"frame"` sets keys. Others go to 0 unless `keep`. Mouth shapes aa ih ou ee oh are for speech.
///
/// Also what drawings cheat for a shot: wideShoulders, longNeck, bigHead, bigLeftHand, bigRightHand (0 = as built, 1 = strong). These stay as they are until you name them.
#[derive(Deserialize, JsonSchema)]
struct Show {
    character: Option<String>,
    /// name -> 0 .. 1; or just one name
    expressions: Value,
    /// leave the other expressions as they are
    #[serde(default)]
    keep: bool,
    /// also set animation keys at this frame
    frame: Option<f32>,
}
fn expression(s: &mut Session, p: Show) -> Result<Value> {
    let n = match (which(s, p.character.as_deref()), p.character.as_deref()) {
        (Ok(n), _) => n,
        (Err(e), Some(n)) => if matches!(s.doc.object(n).map(|o| &o.data), Ok(ObjectData::Armature(_))) { n.to_string() } else { return Err(e) },
        (Err(e), None) => return Err(e),
    };
    let ObjectData::Armature(data) = s.doc.object(&n)?.data.clone() else { return Err(Error::invalid(format!("\"{n}\" is not an armature"))) };
    let has = s.doc.armature(&data)?.expressions.clone();
    let known: Vec<String> = has.keys().cloned().collect();
    let want: IndexMap<String, f32> = match &p.expressions {
        Value::String(e) => [(e.clone(), 1.0)].into_iter().collect(),
        Value::Object(o) => o.iter().map(|(k, v)| v.as_f64().map(|v| (k.clone(), v as f32)).ok_or_else(|| Error::invalid(format!("expressions.{k} must be a number from 0 to 1, not {v}")))).collect::<Result<_>>()?,
        v => return Err(Error::invalid(format!("expressions: {{\"happy\": 1}} or \"happy\", not {v}"))),
    };
    if let Some(bad) = want.keys().find(|k| !known.contains(k)) {
        return Err(Error::not_found("expression", bad, known.iter().map(|k| &**k)));
    }
    let old = s.doc.object(&n)?.expressions.clone();
    let touched: Vec<String> = if p.keep { want.keys().cloned().collect() } else { old.keys().filter(|k| has.get(*k).is_none_or(|e| e.bones.is_empty())).chain(want.keys()).cloned().collect::<IndexSet<_>>().into_iter().collect() };
    let before = match p.frame {
        Some(f) => s.doc.ensure_action(Kind::Object, &n)?.fcurves.iter().filter(|c| c.data_path.starts_with("expressions[")).flat_map(|c| c.keyframes.iter().map(|k| k.frame)).filter(|t| *t < f).reduce(f32::max),
        None => None,
    };
    for k in &touched {
        let v = want.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        s.doc.object_mut(&n)?.expressions.insert(k.clone(), v);
        if let Some(f) = p.frame {
            let path = format!("expressions[\"{k}\"]");
            // an expression that starts here was off at the key before
            if let Some(t) = before.filter(|t| s.doc.ensure_action(Kind::Object, &n).is_ok_and(|a| !a.fcurves.iter().any(|c| c.data_path == path && c.keyframes.first().is_some_and(|k| k.frame <= *t)))) {
                s.doc.key(Kind::Object, &n, &path, t, &[0.0], Interpolation::default())?;
            }
            s.doc.key(Kind::Object, &n, &path, f, &[v], Interpolation::default())?;
        }
    }
    let now: serde_json::Map<String, Value> = s.doc.object(&n)?.expressions.iter().filter(|e| *e.1 != 0.0).map(|(k, v)| (k.clone(), num(*v))).collect();
    Ok(json!({ "character": n, "expressions": now }))
}

/// What a character is made of: its description, meshes, bones by role, expressions and swinging parts.
#[derive(Deserialize, JsonSchema)]
struct Info {
    /// left out = list all characters, or the only one in full
    character: Option<String>,
}
fn info(s: &mut Session, p: Info) -> Result<Value> {
    let all = character::all(&s.doc);
    if p.character.is_none() && all.len() != 1 {
        return Ok(json!({ "characters": all }));
    }
    let n = which(s, p.character.as_deref())?;
    let ObjectData::Armature(data) = s.doc.object(&n)?.data.clone() else { return Err(Error::invalid(format!("\"{n}\" is not an armature"))) };
    let a = s.doc.armature(&data)?;
    let parts = character::parts(&s.doc, &n);
    Ok(json!({
        "name": n, "description": character::spec_of(&s.doc, &n)?, "objects": parts, "bones": a.bones.len(),
        "expressions": a.expressions.iter().filter(|(_, e)| e.bones.is_empty()).map(|(n, _)| n).collect::<Vec<_>>(),
        "cheats": a.expressions.iter().filter(|(_, e)| !e.bones.is_empty()).map(|(n, _)| n).collect::<Vec<_>>(), "springs": a.springs.iter().map(|c| &c.name).collect::<Vec<_>>(),
    }))
}

/// Everything there is to choose from: finished characters, outfits, and the words for hair, clothes, accessories, eyes and so on.
#[derive(Deserialize, JsonSchema)]
struct Words {
    /// only this list: characters, outfits, hair, fringe, beards, top, bottom, over, shoes, socks, prints, accessories, eyes, faces, noses, skin, marks, expressions, cheats
    of: Option<String>,
}
fn list(_: &mut Session, p: Words) -> Result<Value> {
    let mut all: serde_json::Map<String, Value> = words::lists().into_iter().map(|(k, v)| (k.into(), json!(v))).collect();
    all.insert("characters".into(), json!(presets::cast()));
    all.insert("expressions".into(), json!(character::faces::faces().iter().map(|f| f.name).collect::<Vec<_>>()));
    all.insert("cheats".into(), character::cheats::CHEATS.iter().map(|c| (c.name.to_string(), json!(c.about))).collect());
    match p.of.as_deref() {
        None => Ok(Value::Object(all)),
        Some(k) => all.get(k).map(|v| json!({ k: v })).ok_or_else(|| Error::not_found("list", k, all.keys().map(|k| &**k))),
    }
}

pub(super) fn register(r: &mut Registry) {
    r.op("character.create", create);
    r.op("character.set", set);
    r.op("character.outfit", outfit);
    r.op("character.hair", hair);
    r.op("character.expression", expression);
    r.op("character.info", info).read_only();
    r.op("character.presets", list).read_only();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(s: &mut Session, op: &str, p: Value) -> Value {
        s.call(op, p).unwrap_or_else(|e| panic!("{op}: {e}")).result
    }

    #[test]
    fn a_change_keeps_the_pose_and_the_rest_of_the_description() {
        let mut s = Session::new();
        call(&mut s, "character.create", json!({ "name": "Aiko", "hair": "bob", "location": [1, 2, 0] }));
        call(&mut s, "pose.set", json!({ "armature": "Aiko", "bones": { "leftUpperArm": { "raise": 90 } } }));
        let before = s.doc.object("Aiko").unwrap().pose.bones["LeftUpperArm"].clone();
        call(&mut s, "character.outfit", json!({ "outfit": "hoodie" }));
        call(&mut s, "character.hair", json!({ "color": "#3a4f9c" }));
        call(&mut s, "character.set", json!({ "age": 30 }));
        let o = s.doc.object("Aiko").unwrap();
        assert_eq!(o.location, vec3(1.0, 2.0, 0.0));
        // hands stay at ease
        assert_ne!(o.pose.bones["LeftIndexProximal"].rotation_quaternion, Quat::IDENTITY);
        assert_eq!(format!("{:?}", o.pose.bones["LeftUpperArm"]), format!("{before:?}"));
        let d = call(&mut s, "character.info", json!({}))["description"].clone();
        assert_eq!((&d["hair"]["style"], &d["hair"]["color"], &d["outfit"]["preset"], &d["age"]), (&json!("bob"), &json!("#3a4f9c"), &json!("hoodie"), &json!(30.0)));
        // nothing of the first version is left behind
        assert_eq!(s.doc.materials.keys().filter(|k| k.contains("Hair")).count(), s.doc.materials.keys().filter(|k| k.starts_with("Aiko") && k.contains("Hair")).count());
        assert!(!s.doc.objects.contains_key("Aiko Over") && !s.doc.meshes.contains_key("Aiko Over"));
    }
    #[test]
    fn expressions_get_keys_and_fade_in_from_the_key_before() {
        let mut s = Session::new();
        call(&mut s, "character.create", json!({ "name": "Ren", "preset": "boy" }));
        call(&mut s, "character.expression", json!({ "expressions": "happy", "frame": 1 }));
        call(&mut s, "character.expression", json!({ "expressions": { "angry": 1 }, "frame": 13 }));
        let a = s.doc.ensure_action(Kind::Object, "Ren").unwrap();
        let keys = |n: &str| a.fcurves.iter().find(|c| c.data_path == format!("expressions[\"{n}\"]")).unwrap().keyframes.iter().map(|k| (k.frame, k.value)).collect::<Vec<_>>();
        assert_eq!(keys("happy"), [(1.0, 1.0), (13.0, 0.0)]);
        assert_eq!(keys("angry"), [(1.0, 0.0), (13.0, 1.0)]);
    }
    /// Cheats are shown, keyed and left alone by faces, and tools that read poses back do not double them.
    #[test]
    fn a_shot_can_cheat_the_body() {
        let mut s = Session::new();
        call(&mut s, "character.create", json!({ "name": "Mira", "preset": "sailor_girl" }));
        let at = |s: &mut Session| {
            let e = s.eval();
            let ObjectData::Armature(a) = &s.doc.object("Mira").unwrap().data else { panic!() };
            let a = s.doc.armature(a).unwrap().clone();
            let bone = |n: &str| e.objects["Mira"].bones[a.bones.get_index_of(n).unwrap()];
            let wide = bone("LeftUpperArm").translation.distance(bone("RightUpperArm").translation);
            [wide, bone("LeftHand").matrix3.x_axis.length(), bone("LeftIndexDistal").matrix3.x_axis.length(), bone("Head").translation.z, bone("Head").matrix3.x_axis.length()]
        };
        let before = at(&mut s);
        call(&mut s, "character.expression", json!({ "expressions": { "wideShoulders": 1, "bigLeftHand": 0.5, "bigHead": 1, "longNeck": 1 }, "frame": 1 }));
        call(&mut s, "character.expression", json!({ "expressions": "happy", "frame": 1 }));
        let cheated = at(&mut s);
        assert!((cheated[0] / before[0] - 1.5).abs() < 0.02 && (cheated[1] - 1.35).abs() < 1e-3 && (cheated[2] - 1.35).abs() < 1e-3, "{before:?} {cheated:?}");
        assert!(cheated[3] > before[3] + 0.02 && (cheated[4] - 1.35).abs() < 1e-3, "{before:?} {cheated:?}");
        call(&mut s, "pose.set", json!({ "armature": "Mira", "bones": { "leftShoulder": { "raise": 10 }, "head": { "turn": 20 } } }));
        assert!((at(&mut s)[4] - 1.35).abs() < 1e-3);
        let posed = at(&mut s);
        call(&mut s, "anim.bake", json!({ "objects": "Mira", "frame_start": 1, "frame_end": 3 }));
        let baked = at(&mut s);
        assert!(posed.iter().zip(&baked).all(|(a, b)| (a - b).abs() < 2e-3), "{posed:?} {baked:?}");
        call(&mut s, "character.expression", json!({ "expressions": { "wideShoulders": 0, "bigLeftHand": 0, "bigHead": 0, "longNeck": 0 }, "frame": 1 }));
        assert!((at(&mut s)[0] - before[0]).abs() < 0.02 && (at(&mut s)[4] - 1.0).abs() < 1e-3);
        assert_eq!(call(&mut s, "character.info", json!({}))["cheats"].as_array().unwrap().len(), 5);
    }
    #[test]
    fn wrong_words_say_what_fits() {
        let mut s = Session::new();
        let mut bad = |op: &str, p: Value, says: &str| { let e = s.call(op, p).unwrap_err().to_string(); assert!(e.contains(says), "{e}") };
        bad("character.outfit", json!({ "outfit": "hoodie" }), "character.create");
        bad("character.create", json!({ "hair": "pigtails" }), "twin_tails");
        bad("character.create", json!({ "outfit": { "top": "jumper" } }), "sweater");
        bad("character.create", json!({ "accessories": ["spectacles"] }), "round_glasses");
        bad("character.create", json!({ "outfit": "pirate" }), "school_sailor");
        bad("character.create", json!({ "preset": "nobody" }), "girl");
        bad("character.create", json!({ "age": 900 }), "110");
        bad("character.create", json!({ "skin": "plaid" }), "fair");
        assert!(s.doc.objects.values().all(|o| !matches!(o.data, ObjectData::Armature(_))));
    }
}
