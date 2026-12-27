//! The words a description may use, and what to say to words that are not among them.

use super::{marks, presets, spec::*};
use genga_core::*;

/// Every list of words, by name.
pub fn lists() -> IndexMap<&'static str, Vec<String>> {
    fn all<T: Copy>(v: &[T], word: fn(T) -> String) -> Vec<String> {
        v.iter().map(|x| word(*x)).collect()
    }
    let plain = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    [
        ("characters", presets::cast().keys().map(|k| k.to_string()).collect()),
        ("outfits", presets::outfits().keys().map(|k| k.to_string()).collect()),
        ("styles", all(Style::ALL, Style::word)),
        ("gender", all(Gender::ALL, Gender::word)),
        ("skin", SKINS.iter().map(|s| s.0.to_string()).collect()),
        ("faces", all(FaceShape::ALL, FaceShape::word)),
        ("noses", all(Nose::ALL, Nose::word)),
        ("scars", plain(&["cheek", "eye", "nose"])),
        ("eyes", all(EyeShape::ALL, EyeShape::word)),
        ("pupils", all(Pupil::ALL, Pupil::word)),
        ("hair", all(HairStyle::ALL, HairStyle::word)),
        ("fringe", all(Fringe::ALL, Fringe::word)),
        ("hair_mix", plain(&["tips", "inner", "streaks", "fringe", "half"])),
        ("beards", all(Beard::ALL, Beard::word)),
        ("top", all(Top::ALL, Top::word)),
        ("bottom", all(Bottom::ALL, Bottom::word)),
        ("over", all(Over::ALL, Over::word)),
        ("shoes", all(Shoes::ALL, Shoes::word)),
        ("socks", all(Socks::ALL, Socks::word)),
        ("prints", all(Print::ALL, Print::word)),
        ("accessories", all(Accessory::ALL, Accessory::word)),
        ("marks", plain(marks::MARKS)),
    ]
    .into_iter()
    .collect()
}
/// Field of a description -> its list.
const FIELDS: &[(&str, &str)] = &[
    ("style", "styles"), ("gender", "gender"), ("face.shape", "faces"), ("face.nose_shape", "noses"), ("face.scar", "scars"), ("eyes.shape", "eyes"), ("eyes.pupil", "pupils"),
    ("hair.style", "hair"), ("hair.fringe", "fringe"), ("hair.mix", "hair_mix"), ("hair.beard", "beards"), ("outfit.preset", "outfits"),
    ("outfit.top", "top"), ("outfit.bottom", "bottom"), ("outfit.over", "over"), ("outfit.shoes", "shoes"), ("outfit.socks", "socks"), ("accessories", "accessories"),
];
/// Other names people use, with what comes nearest.
const NEAR: &[(&str, &[&str])] = &[
    ("pigtails", &["twin_tails", "twin_braids"]), ("bunches", &["twin_tails"]), ("mohican", &["mohawk"]), ("crew_cut", &["buzz", "short"]), ("shaved", &["buzz", "bald", "undercut"]), ("dreadlocks", &["braid", "twin_braids", "curly"]),
    ("pixie", &["short", "bob"]), ("slicked_back", &["swept_back", "undercut"]), ("pompadour", &["swept_back", "undercut"]), ("quiff", &["swept_back", "swept"]), ("drills", &["ringlets"]), ("corkscrew", &["ringlets"]), ("chignon", &["low_bun"]),
    ("topknot", &["bun"]), ("samurai", &["pony_tail", "bun"]), ("space_buns", &["twin_buns"]), ("odango", &["twin_buns", "twin_tails"]), ("shaggy", &["messy", "long_spiky"]), ("tousled", &["messy"]), ("mullet", &["long_spiky"]), ("mane", &["long_spiky"]),
    ("straight", &["long_straight", "hime", "bob"]), ("long", &["long_straight", "wavy", "hime"]), ("fade", &["undercut", "buzz"]), ("parted", &["side_part", "swept"]), ("perm", &["curly", "wavy"]), ("plait", &["braid", "twin_braids"]), ("fluffy", &["curly", "messy"]),
    ("bangs", &["natural", "blunt"]), ("curtain", &["middle"]), ("mustache", &["moustache"]), ("handlebar", &["moustache"]), ("shadow", &["stubble"]), ("sideburns", &["short"]), ("bushy", &["full", "long"]),
    ("slanted", &["sharp", "cat"]), ("fox", &["closed", "narrow", "cat"]), ("smiling", &["closed"]), ("shut", &["closed"]), ("big", &["round"]), ("large", &["round"]), ("squint", &["narrow", "sleepy"]), ("sad", &["droopy"]), ("tired", &["sleepy", "droopy"]), ("button", &["small", "round", "dot"]),
    ("skinny", &["gaunt", "long"]), ("hollow", &["gaunt"]), ("wide", &["broad", "square"]), ("chubby", &["round"]), ("diamond", &["heart", "sharp"]), ("triangle", &["heart", "sharp"]), ("aquiline", &["hooked"]), ("flat", &["broad", "small"]),
    ("jumper", &["sweater"]), ("pullover", &["sweater"]), ("sweatshirt", &["sweater", "hoodie"]), ("tee", &["t_shirt"]), ("polo", &["polo_shirt"]), ("yukata", &["kimono"]), ("robe", &["kimono"]), ("gown", &["dress"]), ("sundress", &["dress"]), ("one_piece", &["dress"]),
    ("singlet", &["tank"]), ("vest_top", &["tank"]), ("uniform", &["sailor", "gakuran", "shirt"]), ("tunic", &["kurta"]), ("sherwani", &["kurta", "gakuran"]), ("choli", &["sari"]),
    ("pants", &["trousers", "jeans", "sweat_pants"]), ("slacks", &["trousers"]), ("joggers", &["sweat_pants"]), ("tights", &["leggings"]), ("mini_skirt", &["skirt", "pleated_skirt"]), ("salwar", &["churidar", "wide_trousers"]), ("dhoti", &["wide_trousers", "long_skirt"]),
    ("trench_coat", &["long_coat", "coat"]), ("overcoat", &["coat", "long_coat"]), ("parka", &["coat", "jacket"]), ("waistcoat", &["vest"]), ("suit", &["blazer"]), ("leather_jacket", &["jacket", "bomber"]), ("breastplate", &["armour"]), ("armor", &["armour"]), ("knight", &["armour"]),
    ("trainers", &["sneakers"]), ("heels", &["pumps"]), ("flip_flops", &["sandals"]), ("clogs", &["geta"]), ("shoes", &["loafers", "sneakers"]), ("stockings", &["over", "tights"]),
    ("spectacles", &["glasses", "round_glasses"]), ("shades", &["sunglasses"]), ("katana", &["sword_hip", "sword_back"]), ("sword", &["sword_hip", "sword_back"]), ("cloak", &["cape"]), ("mantle", &["cape"]), ("bandana", &["headband"]), ("hachimaki", &["headband"]),
    ("bow", &["hair_ribbon", "ribbon", "bow_tie"]), ("face_mask", &["mask"]), ("surgical_mask", &["mask"]), ("band_aid", &["plaster"]), ("bandage", &["plaster", "eye_patch"]), ("bag", &["school_bag", "satchel", "backpack"]), ("rucksack", &["backpack"]), ("randoseru", &["backpack"]),
    ("wizard_hat", &["witch_hat"]), ("beret", &["beanie", "cap"]), ("fedora", &["hat"]), ("tiara", &["crown", "hairband"]), ("necklace", &["choker"]), ("alice_band", &["hairband"]), ("headset", &["headphones"]), ("animal_ears", &["cat_ears"]), ("tie", &["neck_tie"]), ("pouch", &["pouch_belt"]), ("flower", &["hair_flower", "flowers"]), ("barrette", &["hair_clip"]),
    ("chequered", &["checks"]), ("plaid", &["tartan"]), ("polka_dots", &["dots"]), ("floral", &["flowers"]), ("striped", &["stripes"]), ("realistic", &["semi_real"]), ("super_deformed", &["chibi"]), ("woman", &["female"]), ("girl", &["female"]), ("man", &["male"]), ("boy", &["male"]),
];

fn plain(w: &str) -> String {
    w.trim().to_lowercase().replace([' ', '-'], "_")
}
/// The word of a list that is meant, or an error with the nearest ones.
fn meant(field: &str, list: &str, w: &str, all: &IndexMap<&'static str, Vec<String>>) -> Result<String> {
    let own = &all[list];
    let tight = |s: &str| s.replace('_', "");
    let p = plain(w);
    if let Some(x) = own.iter().find(|x| **x == p || tight(x) == tight(&p) || tight(x) == tight(&p).trim_end_matches('s')) {
        return Ok(x.clone());
    }
    let has = |l: &Vec<String>, w: &str| l.iter().any(|x| x == w);
    // by meaning, then by letters
    let mut near: Vec<String> = NEAR.iter().filter(|n| p.contains(n.0) || (p.len() > 3 && n.0.contains(&*p))).flat_map(|n| n.1).filter(|x| has(own, x)).map(|x| x.to_string()).collect();
    let parts: Vec<&str> = p.split('_').filter(|s| s.len() > 2).collect();
    near.extend(own.iter().filter(|x| parts.iter().any(|q| x.contains(q) || (x.len() > 3 && q.contains(&***x)))).cloned());
    near.extend(error::closest(&p, own.iter().map(|s| &**s)).map(String::from));
    let mut seen = IndexSet::new();
    near.retain(|x| seen.insert(x.clone()));
    near.truncate(4);
    let mut e = format!("{field}: \"{w}\" is not known");
    if !near.is_empty() {
        e += &format!("; nearest: {}", near.join(", "));
    }
    if let Some((f, _)) = FIELDS.iter().find(|f| f.1 != list && all[f.1].iter().any(|x| *x == p && p != "none")) {
        e += &format!("; as {f} it is known");
    }
    Err(Error::invalid(if near.is_empty() || own.len() <= 24 { format!("{e}. All: {}", own.join(", ")) } else { format!("{e}. All: character.presets {{\"of\": \"{list}\"}}") }))
}

/// `"outfit": "suit"`, `"hair": "bob"` and one accessory instead of a list become the full form.
pub fn unfold(v: &mut Value) -> Result<()> {
    let top = v.as_object_mut().ok_or_else(|| Error::invalid("a character is described by an object: {\"gender\": \"female\", \"hair\": \"bob\", ...}"))?;
    for (k, inner) in [("outfit", "preset"), ("hair", "style"), ("eyes", "shape"), ("face", "shape")] {
        match top.get(k) {
            Some(Value::String(s)) => { let s = s.clone(); top.insert(k.into(), json!({ inner: s })); }
            Some(Value::Null) => { top.remove(k); }
            _ => {}
        }
    }
    // words people put one level too high or into the neighbouring part
    for (from, to) in [("beard", "hair.beard"), ("face.beard", "hair.beard"), ("fringe", "hair.fringe"), ("hair_color", "hair.color"), ("eye_color", "eyes.color"), ("top", "outfit.top"), ("bottom", "outfit.bottom"), ("over", "outfit.over"), ("shoes", "outfit.shoes"), ("socks", "outfit.socks"), ("outfit.accessories", "accessories")] {
        let x = match from.split_once('.') { Some((a, b)) => top.get_mut(a).and_then(|a| a.as_object_mut()).and_then(|a| a.remove(b)), None => top.remove(from) };
        let Some(x) = x else { continue };
        match to.split_once('.') {
            Some((a, b)) => { if let Some(m) = top.entry(a).or_insert_with(|| json!({})).as_object_mut() { m.entry(b).or_insert(x); } }
            None => { top.entry(to).or_insert(x); }
        }
    }
    if let Some(a) = top.get_mut("accessories").filter(|a| a.is_string() || a.get("type").is_some()) {
        *a = json!([a.take()]);
    }
    Ok(())
}
/// A description from JSON. Words may be written loosely ("Twin Tails"), and errors say what fits.
pub fn read(mut v: Value) -> Result<Spec> {
    unfold(&mut v)?;
    let all = lists();
    for (field, list) in FIELDS {
        let mut at = Some(&mut v);
        for k in field.split('.') {
            at = at.and_then(|a| a.get_mut(k));
        }
        let Some(at) = at else { continue };
        let fix = |x: &mut Value| -> Result<()> {
            if let Some(w) = x.as_str() {
                *x = json!(meant(field, list, w, &all)?);
            } else if x.is_object() {
                for (k, l) in [("type", *list), ("print", "prints")] {
                    if let Some(w) = x.get(k).and_then(|w| w.as_str()).map(String::from) {
                        x[k] = json!(meant(&format!("{field}.{k}"), l, &w, &all)?);
                    }
                }
                serde_json::from_value::<PieceSpec<String>>(x.clone()).map_err(|e| Error::invalid(format!("{field}: {e}")))?;
            }
            Ok(())
        };
        match at {
            Value::Array(a) => a.iter_mut().try_for_each(fix)?,
            _ => [at].into_iter().try_for_each(fix)?,
        }
    }
    serde_json::from_value(v.clone()).map_err(|e| {
        // find the part that does not fit
        for (k, x) in v.as_object().into_iter().flatten() {
            if let Err(e) = serde_json::from_value::<Spec>(json!({ k: x })) {
                for (k2, y) in x.as_object().into_iter().flatten() {
                    if let Err(e) = serde_json::from_value::<Spec>(json!({ k: { k2: y } })) {
                        return Error::invalid(format!("{k}.{k2} = {y}: {e}"));
                    }
                }
                return Error::invalid(format!("{k} = {x}: {e}"));
            }
        }
        Error::invalid(e.to_string())
    })
}
