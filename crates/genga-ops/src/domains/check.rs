//! `scene.check`: what a careful artist would see at a glance, each with a call that repairs it.

use crate::{
    domains::{num, place::{Solid, contact, solids}, xyz},
    *,
};
use genga_core::*;
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

/// Look over the scene for typical mistakes: floating, sunken or intersecting objects, wrong scale for the name, subject cut off or hidden, too dark or burnt out, no contrast to the background, z-fighting, missing textures, flipped normals, faces without expression.
///
/// Every finding has a `fix`: an operator call that repairs it. Read the text first: some things are meant to be like that.
#[derive(Deserialize, JsonSchema)]
struct Check {
    /// only these: floating, sunken, overlap, scale, camera, light, contrast, z_fighting, texture, normals, material, expression
    only: Option<Vec<String>>,
    /// not these
    #[serde(default)]
    skip: Vec<String>,
    /// repair everything of at least medium severity right away (as one undo step), then look again
    #[serde(default)]
    fix: bool,
    /// objects that are meant to be as they are: names or patterns
    ignore: Option<Names>,
}
const KINDS: [&str; 12] = ["floating", "sunken", "overlap", "scale", "camera", "light", "contrast", "z_fighting", "texture", "normals", "material", "expression"];

#[derive(Clone, Debug)]
struct Finding {
    kind: &'static str,
    /// 3 = clearly wrong, 2 = probably, 1 = a hint
    weight: u8,
    objects: Vec<String>,
    text: String,
    fix: Value,
}
fn check(s: &mut Session, p: Check) -> Result<Value> {
    for k in p.only.iter().flatten().chain(&p.skip) {
        if !KINDS.contains(&&**k) {
            return Err(Error::not_found("check", k, KINDS));
        }
    }
    let wanted = |k: &str| p.only.as_ref().is_none_or(|o| o.iter().any(|x| x == k)) && !p.skip.iter().any(|x| x == k);
    let ignored = |f: &Finding| p.ignore.as_ref().is_some_and(|n| f.objects.iter().any(|o| n.list().iter().any(|p| matches(p, o))));
    let mut all = look(s, &wanted)?;
    all.retain(|f| !ignored(f));
    let mut fixed = vec![];
    if p.fix {
        // one thing moves another: look again after every round
        for _ in 0..3 {
            let mut any = false;
            let mut touched: HashSet<String> = HashSet::new();
            for f in all.iter().filter(|f| f.weight >= 2 && !f.fix.is_null()) {
                if f.objects.iter().take(1).any(|o| !touched.insert(o.clone())) {
                    continue;
                }
                match s.sub(f.fix["op"].as_str().unwrap_or(""), f.fix["params"].clone()) {
                    Ok(_) => {
                        any = true;
                        fixed.push(f.text.clone());
                    }
                    Err(e) => s.note(format!("{}: could not be repaired: {e}", f.text)),
                }
            }
            all = look(s, &wanted)?;
            all.retain(|f| !ignored(f));
            if !any || all.iter().all(|f| f.weight < 2) {
                break;
            }
        }
    }
    all.sort_by_key(|f| std::cmp::Reverse(f.weight));
    let list: Vec<Value> = all
        .iter()
        .map(|f| {
            let mut v = json!({ "check": f.kind, "severity": (["", "hint", "medium", "high"][f.weight as usize]), "text": f.text, "objects": f.objects });
            if !f.fix.is_null() {
                v["fix"] = f.fix.clone();
            }
            v
        })
        .collect();
    let mut r = json!({ "findings": list, "objects_checked": s.doc.objects.len() });
    if list.is_empty() {
        r["text"] = json!("nothing stands out");
    }
    if p.fix {
        r["fixed"] = json!(fixed);
    }
    Ok(r)
}

/// An object with everything that hangs on it.
struct Thing {
    name: String,
    parts: Vec<usize>,
    bounds: Aabb,
    words: Vec<String>,
}
impl Thing {
    fn is(&self, list: &[&str]) -> bool {
        self.words.iter().any(|w| list.contains(&&**w))
    }
}
/// Lower-case words of a name, singular: "StreetLamps.002" -> street, lamp.
pub(super) fn words(name: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut before = ' ';
    for c in name.chars() {
        if !c.is_alphabetic() || c.is_uppercase() && before.is_lowercase() {
            out.push(String::new());
        }
        if c.is_alphabetic() {
            out.last_mut().unwrap().extend(c.to_lowercase());
        }
        before = c;
    }
    out.retain(|w| !w.is_empty());
    out.into_iter().map(|w| if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") { w[..w.len() - 1].to_string() } else { w }).collect()
}
/// These may hang in the air.
const FLYING: &[&str] = &["bird", "cloud", "balloon", "plane", "airplane", "aeroplane", "helicopter", "drone", "ufo", "spaceship", "ship", "rocket", "star", "moon", "sun", "planet", "lamp", "light", "lantern", "chandelier", "ghost", "butterfly", "bee", "insect", "bat", "dragon", "snow", "snowflake", "rain", "leaf", "petal", "feather", "particle", "spark", "smoke", "fire", "flame", "bubble", "kite", "sky", "backdrop", "background", "ceiling", "roof", "picture", "poster", "painting", "sign", "logo", "text", "title", "arrow", "bullet", "ball", "floating", "flying", "hanging", "island", "camera", "window", "curtain", "clock", "ring", "halo", "fish", "whale", "shark", "asteroid", "water", "fog", "glow", "orb", "magic"];
/// These stand in the ground, or are the ground.
const PLANTED: &[&str] = &["tree", "rock", "stone", "boulder", "post", "pole", "grass", "plant", "flower", "bush", "mountain", "hill", "building", "house", "tower", "castle", "fence", "wall", "pillar", "column", "root", "cactus", "mushroom", "grave", "tombstone", "bridge", "foundation", "boat", "ship", "island", "snow", "water", "sign", "stake", "sword", "flag"];
pub(super) const SURFACES: &[&str] = &["ground", "floor", "terrain", "wall", "room", "ceiling", "backdrop", "background", "sky", "water", "sea", "ocean", "lake", "river", "road", "street", "path", "landscape", "carpet", "rug", "fog", "volume", "domain", "stage", "platform", "base", "grass", "meadow", "lawn", "field", "land", "hill", "mountain", "dune", "pond", "pool", "island", "cliff", "beach", "sand"];
/// Largest side in metres that is still normal for things of this name.
const SIZES: &[(&[&str], f32, f32)] = &[
    (&["chair", "stool", "armchair"], 0.4, 1.5), (&["table", "desk"], 0.4, 4.0), (&["bench", "sofa", "couch"], 0.8, 4.0), (&["bed"], 1.2, 2.8), (&["shelf", "bookshelf", "wardrobe", "cupboard", "cabinet"], 0.4, 4.0), (&["door"], 1.6, 4.0), (&["window"], 0.3, 4.0),
    (&["cup", "mug", "glass"], 0.05, 0.25), (&["plate", "bowl"], 0.08, 0.6), (&["bottle"], 0.08, 0.6), (&["fork", "knife", "spoon"], 0.08, 0.45), (&["book"], 0.08, 0.6), (&["phone", "smartphone"], 0.08, 0.3), (&["laptop", "keyboard"], 0.2, 0.7), (&["apple", "orange", "lemon", "egg"], 0.03, 0.16), (&["banana"], 0.1, 0.35),
    (&["car", "taxi"], 2.2, 7.0), (&["truck", "bus"], 4.0, 20.0), (&["bicycle", "bike", "motorcycle"], 1.0, 3.0), (&["house"], 3.0, 40.0), (&["person", "man", "woman", "human"], 1.2, 2.4), (&["boy", "girl", "child", "kid"], 0.6, 1.9), (&["cat"], 0.2, 1.1), (&["dog"], 0.2, 1.9), (&["horse", "cow"], 1.2, 3.5), (&["mouse", "rat"], 0.03, 0.5), (&["elephant"], 2.0, 8.0),
    (&["tree"], 1.0, 60.0), (&["flower", "rose", "tulip"], 0.05, 2.5), (&["mushroom"], 0.02, 0.5), (&["pencil", "pen"], 0.08, 0.3), (&["shoe", "boot"], 0.1, 0.6), (&["hat"], 0.1, 0.8), (&["sword"], 0.4, 2.2), (&["barrel"], 0.3, 1.8), (&["crate"], 0.2, 3.0), (&["candle"], 0.03, 0.6),
];

fn look(s: &mut Session, wanted: &dyn Fn(&str) -> bool) -> Result<Vec<Finding>> {
    let mut out = vec![];
    let names: Vec<String> = s.doc.objects.keys().cloned().collect();
    let mut parts = solids(s, &names);
    // the box around a turned box is too large: something would seem to be in the ground
    for p in &mut parts {
        let m = p.to_world.matrix3;
        if [m.x_axis, m.y_axis, m.z_axis].iter().any(|c| c.abs().max_element() < 0.9999 * c.length()) {
            p.bounds = p.mesh.positions.iter().fold(Aabb::EMPTY, |b, v| { let v = p.to_world.transform_point3(*v); b.union(&Aabb::new(v, v)) });
        }
    }
    let parts = parts;
    let root = |s: &Session, n: &str| {
        let mut n = n.to_string();
        for _ in 0..64 {
            match &s.doc.objects[&n].parent {
                Some(p) if s.doc.objects.contains_key(p) => n = p.clone(),
                _ => break,
            }
        }
        n
    };
    let mut things: IndexMap<String, Thing> = IndexMap::new();
    let mut owner = vec![0; parts.len()];
    for (i, p) in parts.iter().enumerate() {
        let r = root(s, &p.name);
        let t = things.entry(r.clone()).or_insert_with(|| Thing { words: words(&r), name: r, parts: vec![], bounds: Aabb::EMPTY });
        t.parts.push(i);
        t.bounds = t.bounds.union(&p.bounds);
        owner[i] = things.get_index_of(&root(s, &p.name)).unwrap();
    }
    let things: Vec<Thing> = things.into_values().collect();
    if things.is_empty() {
        return Ok(out);
    }
    let (_, _, wide) = super::light_camera::stage(s, None)?;
    let flat = |t: &Thing| t.bounds.size().min_element() < 0.2 * t.bounds.size().max_element();
    // most of the scene stands on it: hills and houses of one size with it hide that it is the widest
    let carries = |t: &Thing| {
        let (b, on) = (&t.bounds, |o: &Thing| (0..2).all(|k| o.bounds.min[k] >= t.bounds.min[k] && o.bounds.max[k] <= t.bounds.max[k]) && o.bounds.max.z > t.bounds.max.z);
        things.len() > 3 && b.size().z < 0.05 * b.size().x.min(b.size().y) && things.iter().filter(|o| on(o)).count() * 3 > things.len() * 2
    };
    let ground: Vec<bool> = things.iter().map(|t| t.is(SURFACES) || carries(t) || flat(t) && t.parts.iter().any(|i| wide.contains(&parts[*i].name)) || is_shell(t, &things)).collect();
    if wanted("floating") || wanted("sunken") {
        standing(s, &parts, &things, &ground, wanted, &mut out)?;
    }
    if wanted("overlap") {
        overlap(s, &parts, &things, &owner, &ground, &mut out)?;
    }
    if wanted("scale") {
        scale(&things, &ground, &mut out);
    }
    if wanted("z_fighting") {
        z_fighting(s, &parts, &owner, &things, &mut out);
    }
    if wanted("normals") {
        normals(&parts, &mut out);
    }
    if wanted("texture") {
        textures(s, &mut out);
    }
    if wanted("material") {
        materials(s, &parts, &mut out);
    }
    if wanted("expression") {
        expression(s, &mut out);
    }
    if wanted("camera") || wanted("light") || wanted("contrast") {
        picture(s, &parts, &things, &owner, &ground, wanted, &mut out)?;
    }
    Ok(out)
}
/// Rooms and skies: the middle of most other things lies inside.
fn is_shell(t: &Thing, all: &[Thing]) -> bool {
    all.len() > 2 && all.iter().filter(|o| !std::ptr::eq(*o, t) && t.bounds.contains(o.bounds.center()) && o.bounds.size().max_element() < t.bounds.size().max_element() * 0.8).count() * 2 > all.len() - 1 && t.bounds.size().min_element() > 0.3 * t.bounds.size().max_element()
}
/// Materials in use, slot by slot.
fn slots(s: &Session, p: &Solid) -> Vec<Option<String>> {
    let own = &s.doc.objects[&p.name].materials;
    let n = own.len().max(p.mesh.materials.len());
    (0..n).map(|i| own.get(i).cloned().flatten().or_else(|| p.mesh.materials.get(i).cloned().flatten())).collect()
}
/// Lightness and two colour axes in which distances look alike.
fn oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.4122215 * r + 0.5363325 * g + 0.0514459 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.107397 * b).cbrt();
    let s = (0.0883025 * r + 0.2817188 * g + 0.6299787 * b).cbrt();
    [0.2104543 * l + 0.7936178 * m - 0.0040721 * s, 1.9779985 * l - 2.4285922 * m + 0.4505937 * s, 0.0259040 * l + 0.7827718 * m - 0.8086758 * s]
}
pub(super) fn cm(x: f32) -> String {
    if x < 0.01 { format!("{:.1} mm", x * 1000.0) } else if x < 1.0 { format!("{:.1} cm", x * 100.0) } else { format!("{x:.2} m") }
}

fn standing(s: &mut Session, parts: &[Solid], things: &[Thing], ground: &[bool], wanted: &dyn Fn(&str) -> bool, out: &mut Vec<Finding>) -> Result<()> {
    if things.len() < 2 {
        return Ok(());
    }
    let mut hung = vec![false; things.len()];
    let mut found: Vec<(usize, Finding)> = vec![];
    let mut near: Vec<Vec<usize>> = vec![vec![]; things.len()];
    for (i, t) in things.iter().enumerate() {
        if ground[i] {
            continue;
        }
        let h = t.bounds.size().z;
        let tol = (h * 0.015).clamp(0.002, 0.03);
        let own: Vec<String> = t.parts.iter().map(|p| parts[*p].name.clone()).collect();
        let column = |o: &Thing| o.bounds.min.x < t.bounds.max.x && o.bounds.max.x > t.bounds.min.x && o.bounds.min.y < t.bounds.max.y && o.bounds.max.y > t.bounds.min.y;
        let other = |keep: &dyn Fn(usize, &Thing) -> bool| -> Vec<String> { things.iter().enumerate().filter(|(j, o)| *j != i && keep(*j, o)).flat_map(|(_, o)| o.parts.iter().map(|p| parts[*p].name.clone())).collect() };
        // under the ground?
        let floor = other(&|j, o| ground[j] && column(o) && !o.is(&["ceiling", "sky", "backdrop", "background", "wall", "room", "fog", "volume", "domain", "water", "sea", "ocean"]));
        if wanted("sunken") && !floor.is_empty() && h > 1e-4 {
            let mut levels: Vec<(f32, String)> = vec![];
            let (c, e) = (t.bounds.center(), t.bounds.size() * 0.3);
            for (x, y) in [(0.0, 0.0), (-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let from = vec3(c.x + x * e.x, c.y + y * e.y, t.bounds.max.z + h * 4.0 + 1.0);
                let hit = parts.iter().filter(|p| floor.contains(&p.name)).filter_map(|p| p.ray(from, Vec3::NEG_Z, 1e6).map(|r| (r.1.z, p.name.clone()))).max_by(|a, b| a.0.total_cmp(&b.0));
                levels.extend(hit);
            }
            levels.sort_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((z, g)) = levels.get(levels.len() / 2) {
                let deep = z - t.bounds.min.z;
                let allowed = if t.is(PLANTED) { h * 0.5 } else { (h * 0.03).max(0.004) };
                if deep > allowed {
                    let all = if deep >= h * 0.98 { "completely below".into() } else { format!("{} ({:.0} % of its height) deep in", cm(deep), deep / h * 100.0) };
                    found.push((i, Finding { kind: "sunken", weight: if deep > h * 0.15 { 3 } else { 2 }, objects: vec![t.name.clone()], text: format!("\"{}\" is {all} \"{g}\"", t.name), fix: json!({ "op": "place.on", "params": { "objects": t.name, "target": g, "at": "keep", "surface": true } }) }));
                    continue;
                }
            }
        }
        if !wanted("floating") || t.is(FLYING) {
            continue;
        }
        // touching something?
        let grown = Aabb::new(t.bounds.min - Vec3::splat(tol), t.bounds.max + Vec3::splat(tol));
        near[i] = things.iter().enumerate().filter(|(j, o)| *j != i && o.bounds.min.cmple(grown.max).all() && o.bounds.max.cmpge(grown.min).all()).filter(|(_, o)| touches(parts, t, o, tol)).map(|x| x.0).collect();
        if !near[i].is_empty() {
            continue;
        }
        let below = other(&|j, o| column(o) && (o.bounds.min.z < t.bounds.min.z || ground[j]));
        if below.is_empty() {
            continue;
        }
        if let Some(d) = contact(s, &own, &below, Vec3::NEG_Z)?.filter(|d| *d > tol) {
            hung[i] = true;
            let high = d > h * 0.05 + 0.01;
            found.push((i, Finding { kind: "floating", weight: if high { 3 } else { 2 }, objects: vec![t.name.clone()], text: format!("\"{}\" floats {} above what is below it", t.name, cm(d)), fix: json!({ "op": "place.drop", "params": { "objects": t.name } }) }));
        }
    }
    // a pile in the air: everything that only touches floating things floats too; report the lowest
    out.extend(found.into_iter().map(|f| f.1));
    let _ = hung;
    Ok(())
}
/// Is some point of one within `tol` of the other?
fn touches(parts: &[Solid], a: &Thing, b: &Thing, tol: f32) -> bool {
    a.parts.iter().any(|i| {
        b.parts.iter().any(|j| {
            let (x, y) = (&parts[*i], &parts[*j]);
            let gap = (x.bounds.min - y.bounds.max).max(y.bounds.min - x.bounds.max).max_element();
            gap <= tol && [(x, y), (y, x)].iter().any(|(p, q)| {
                let k = q.to_world.to_scale_rotation_translation().0.abs().min_element().max(1e-6);
                let far = Aabb::new(q.bounds.min - Vec3::splat(tol), q.bounds.max + Vec3::splat(tol));
                p.points().filter(|v| far.contains(*v)).any(|v| {
                    let l = q.to_local.transform_point3(v);
                    q.bvh.nearest(l, tol / k).is_some() || q.bvh.contains(l)
                })
            })
        })
    })
}

fn overlap(s: &mut Session, parts: &[Solid], things: &[Thing], owner: &[usize], ground: &[bool], out: &mut Vec<Finding>) -> Result<()> {
    const HOLDERS: &[&str] = &["car", "house", "room", "bottle", "box", "pot", "aquarium", "bowl", "jar", "basket", "bag", "vase", "bed", "sofa", "water", "chest", "glass", "cup", "mug", "liquid", "soil", "snow", "smoke", "fire", "cloth", "dress", "shirt", "hair", "hat", "pillow", "cushion", "blanket"];
    let names: Vec<String> = parts.iter().map(|p| p.name.clone()).collect();
    if names.len() < 2 {
        return Ok(());
    }
    let r = s.sub("place.overlaps", json!({ "objects": names, "tolerance": 0.002 }))?;
    let index: HashMap<&str, usize> = parts.iter().enumerate().map(|(i, p)| (&*p.name, i)).collect();
    let mut worst: IndexMap<(usize, usize), (f32, bool)> = IndexMap::new();
    for o in r["overlaps"].as_array().into_iter().flatten() {
        let (Some(i), Some(j)) = (o["a"].as_str().and_then(|n| index.get(n)), o["b"].as_str().and_then(|n| index.get(n))) else { continue };
        let (a, b) = (owner[*i].min(owner[*j]), owner[*i].max(owner[*j]));
        let e = worst.entry((a, b)).or_insert((0.0, false));
        let mut deep = o["depth"].as_f64().unwrap_or(0.0) as f32;
        if deep == 0.0 {
            // they cross without a corner of one inside the other
            let (p, q) = (&parts[*i].bounds, &parts[*j].bounds);
            deep = (p.max.min(q.max) - p.min.max(q.min)).min_element().max(0.0);
        }
        e.0 = e.0.max(deep);
        e.1 |= o["how"].as_str().is_some_and(|h| h.contains("inside"));
    }
    for ((a, b), (deep, inside)) in worst {
        let (x, y) = (&things[a], &things[b]);
        if ground[a] || ground[b] || x.is(HOLDERS) || y.is(HOLDERS) || x.is(PLANTED) && y.is(PLANTED) {
            continue;
        }
        // "Window Frame" and "Window Sill" belong together, "Chair Left" and "Chair Right" do not
        const SAME: &[&str] = &["left", "right", "front", "back", "one", "two", "three", "a", "b", "c", "big", "small", "old", "new"];
        let part = |t: &Thing| t.words.len() > 1 && !t.words[1..].iter().all(|w| SAME.contains(&&**w));
        if x.words.first() == y.words.first() && x.words != y.words && part(x) && part(y) {
            continue;
        }
        let (small, big) = if x.bounds.size().length() < y.bounds.size().length() { (x, y) } else { (y, x) };
        let size = small.bounds.size();
        if deep < size.min_element() * 0.08 && deep < size.max_element() * 0.03 && !(inside && deep > 0.0) {
            continue;
        }
        // the shortest way out, sideways or up
        let (p, q) = (&small.bounds, &big.bounds);
        let ways = [vec3(q.max.x - p.min.x, 0.0, 0.0), vec3(q.min.x - p.max.x, 0.0, 0.0), vec3(0.0, q.max.y - p.min.y, 0.0), vec3(0.0, q.min.y - p.max.y, 0.0), vec3(0.0, 0.0, q.max.z - p.min.z)];
        let way = ways.into_iter().min_by(|a, b| a.length().total_cmp(&b.length())).unwrap() * 1.001;
        out.push(Finding { kind: "overlap", weight: 2, objects: vec![small.name.clone(), big.name.clone()], text: if inside { format!("\"{}\" is inside \"{}\"", small.name, big.name) } else { format!("\"{}\" and \"{}\" cut {} into each other", small.name, big.name, cm(deep.max(0.001))) }, fix: json!({ "op": "object.transform", "params": { "objects": small.name, "move": xyz(way) } }) });
    }
    Ok(())
}

fn scale(things: &[Thing], ground: &[bool], out: &mut Vec<Finding>) {
    // how much larger than usual each known thing is
    let mut known: Vec<(usize, f32)> = vec![];
    for (i, t) in things.iter().enumerate() {
        if ground[i] {
            continue;
        }
        // "Bottle of Wine" is a bottle, "Table Lamp" a lamp
        let w = t.words.iter().position(|w| w == "of" || w == "with").map_or(&t.words[..], |n| &t.words[..n]);
        let Some((_, lo, hi)) = w.last().and_then(|w| SIZES.iter().find(|s| s.0.contains(&&**w))) else { continue };
        let size = t.bounds.size().max_element();
        let off = if size > *hi { size / hi } else if size < *lo { size / lo } else { 1.0 };
        known.push((i, off));
    }
    // a doll's house is consistent in itself: only what stands out from the rest is wrong
    let mut offs: Vec<f32> = known.iter().map(|k| k.1).collect();
    offs.sort_by(f32::total_cmp);
    let usual = if offs.len() >= 3 { offs[offs.len() / 2] } else { 1.0 };
    for (i, off) in known {
        let r = off / usual;
        if (0.6..=1.7).contains(&r) {
            continue;
        }
        let t = &things[i];
        let size = t.bounds.size().max_element();
        let factor = 1.0 / r * if r > 1.0 { 0.75 } else { 1.35 };
        out.push(Finding { kind: "scale", weight: if (0.33..=3.0).contains(&r) { 2 } else { 3 }, objects: vec![t.name.clone()], text: format!("\"{}\" is {} {}, {} for its name", t.name, cm(size), if t.bounds.size().z >= size * 0.99 { "tall" } else { "long" }, if r > 1.0 { "very big" } else { "very small" }), fix: json!({ "op": "object.transform", "params": { "objects": t.name, "resize": num(factor) } }) });
    }
}

fn z_fighting(s: &Session, parts: &[Solid], owner: &[usize], things: &[Thing], out: &mut Vec<Finding>) {
    let look = |p: &Solid| slots(s, p);
    let mut seen = HashSet::new();
    for i in 0..parts.len() {
        for j in 0..parts.len() {
            let (a, b) = (&parts[i], &parts[j]);
            if i == j || seen.contains(&(j, i)) || (a.bounds.min - b.bounds.max).max(b.bounds.min - a.bounds.max).max_element() > 1e-4 {
                continue;
            }
            // the same look twice does not flicker
            if look(a) == look(b) && owner[i] == owner[j] {
                continue;
            }
            let eps = (a.bounds.size().length().min(b.bounds.size().length()) * 5e-5).clamp(1e-6, 2e-4);
            let k = b.to_world.to_scale_rotation_translation().0.abs().min_element().max(1e-6);
            let n = a.mesh.face_count();
            let step = (n / 1500).max(1);
            let (mut area, mut way) = (0f32, Vec3::ZERO);
            for f in (0..n).step_by(step) {
                let v = a.mesh.face_verts(f);
                let p: Vec<Vec3> = v.iter().map(|v| a.to_world.transform_point3(a.mesh.positions[*v as usize])).collect();
                let c = p.iter().sum::<Vec3>() / p.len() as f32;
                if !b.bounds.contains(c) && !Aabb::new(b.bounds.min - Vec3::splat(eps), b.bounds.max + Vec3::splat(eps)).contains(c) {
                    continue;
                }
                let cross = (1..p.len() - 1).map(|i| (p[i] - p[0]).cross(p[i + 1] - p[0])).sum::<Vec3>();
                let normal = cross.normalize_or_zero();
                let Some(h) = b.bvh.nearest(b.to_local.transform_point3(c), eps / k) else { continue };
                let m = Vec3::from(b.to_local.matrix3.transpose() * Vec3A::from(h.normal)).normalize_or_zero();
                if normal.dot(m) > 0.9999 {
                    area += cross.length() * 0.5 * step as f32;
                    way += cross;
                }
            }
            let size = a.bounds.size();
            if area > (size.x * size.y).max(size.y * size.z).max(size.x * size.z) * 0.01 && area > 1e-7 {
                seen.insert((i, j));
                let (move_a, small) = (size.length() <= b.bounds.size().length(), size.length().min(b.bounds.size().length()));
                let (m, o) = if move_a { (a, b) } else { (b, a) };
                let same = owner[i] == owner[j];
                let d = way.normalize_or(Vec3::Z) * (small * 0.002).clamp(0.0005, 0.01);
                out.push(Finding { kind: "z_fighting", weight: 2, objects: vec![m.name.clone(), o.name.clone()], text: format!("\"{}\" and \"{}\" have faces in the same place: they will flicker{}", m.name, o.name, if same { format!(" (both in \"{}\")", things[owner[i]].name) } else { String::new() }), fix: json!({ "op": "object.transform", "params": { "objects": m.name, "move": xyz(d) } }) });
            }
        }
    }
}

fn normals(parts: &[Solid], out: &mut Vec<Finding>) {
    let mut done = HashSet::new();
    for p in parts {
        let m = &p.mesh;
        if m.face_count() == 0 || m.face_count() > 400_000 || !done.insert(std::sync::Arc::as_ptr(m)) {
            continue;
        }
        // each edge should be used once in each direction
        let mut uses: HashMap<(u32, u32), i32> = HashMap::with_capacity(m.edge_count());
        let (mut clash, mut volume, mut faces) = (0, 0f64, 0);
        for f in 0..m.face_count() {
            let v = m.face_verts(f);
            for i in 0..v.len() {
                let (a, b) = (v[i], v[(i + 1) % v.len()]);
                let n = uses.entry((a, b)).or_insert(0);
                *n += 1;
                clash += (*n > 1) as usize;
            }
            for i in 1..v.len() - 1 {
                let [a, b, c] = [v[0], v[i], v[i + 1]].map(|v| m.positions[v as usize].as_dvec3());
                volume += a.dot(b.cross(c)) / 6.0;
            }
            faces += 1;
        }
        let closed = uses.keys().all(|(a, b)| uses.contains_key(&(*b, *a)));
        let mirrored = p.to_world.matrix3.determinant() < 0.0;
        let size = m.bounds().size();
        let fix = json!({ "op": "mesh.normals", "params": { "object": p.name, "action": "outward" } });
        if clash == 0 && closed && volume < -1e-9 && volume.abs() > 1e-4 * (size.x * size.y * size.z).abs() as f64 && !words(&p.name).iter().any(|w| ["sky", "room", "backdrop", "background", "outline"].contains(&&**w)) {
            out.push(Finding { kind: "normals", weight: 3, objects: vec![p.name.clone()], text: format!("\"{}\" is inside out: all its faces look inwards", p.name), fix });
        } else if clash > 0 && clash * 2 < faces.max(4) * 4 {
            out.push(Finding { kind: "normals", weight: 2, objects: vec![p.name.clone()], text: format!("some faces of \"{}\" look the wrong way ({clash} edges where neighbours disagree)", p.name), fix });
        }
        let _ = mirrored;
    }
}

fn textures(s: &Session, out: &mut Vec<Finding>) {
    let base = s.doc.path.as_ref().and_then(|p| p.parent().map(|p| p.to_path_buf()));
    let users = |image: &str| -> Vec<String> { s.doc.materials.iter().filter(|(_, m)| m.node_tree.nodes.values().any(|n| n.props.get("image").and_then(|i| i.as_str()) == Some(image))).map(|x| x.0.clone()).collect() };
    for (n, i) in &s.doc.images {
        if !i.packed.is_empty() || i.generated.is_some() || i.filepath.is_empty() {
            continue;
        }
        let p = std::path::Path::new(&i.filepath);
        let full = base.as_ref().map_or(p.to_path_buf(), |b| b.join(p));
        if full.exists() || i.filepath.contains('#') {
            continue;
        }
        // moved together with the document?
        let near = base.as_ref().and_then(|b| {
            let f = p.file_name()?;
            ["", "textures", "images", "maps", "tex"].iter().map(|d| b.join(d).join(f)).find(|p| p.exists())
        });
        let m = users(n);
        let fix = match (near, m.first()) {
            (Some(q), _) => json!({ "op": "prop.set", "params": { "kind": "images", "name": n, "path": "filepath", "value": q } }),
            (None, Some(m)) => {
                let t = &s.doc.materials[m].node_tree;
                let node = t.nodes.iter().find(|(_, x)| x.props.get("image").and_then(|i| i.as_str()) == Some(n)).map(|x| x.0.clone());
                json!({ "op": "node.remove", "params": { "owner": m, "nodes": node } })
            }
            _ => Value::Null,
        };
        out.push(Finding { kind: "texture", weight: 3, objects: m.clone(), text: format!("the picture \"{}\" of {} is not there", i.filepath, if m.is_empty() { format!("image \"{n}\"") } else { format!("material \"{}\"", m.join("\", \"")) }), fix });
    }
    for (n, m) in &s.doc.materials {
        for (k, x) in &m.node_tree.nodes {
            if x.kind == "ShaderNodeTexImage" && x.props.get("image").is_none_or(|i| i.as_str().is_none_or(str::is_empty)) && m.node_tree.links.iter().any(|l| l.from_node == *k) {
                out.push(Finding { kind: "texture", weight: 2, objects: vec![n.clone()], text: format!("material \"{n}\" uses an image node without a picture"), fix: json!({ "op": "node.remove", "params": { "owner": n, "nodes": k } }) });
            }
        }
    }
}

fn materials(s: &Session, parts: &[Solid], out: &mut Vec<Finding>) {
    let bare: Vec<String> = parts.iter().filter(|p| slots(s, p).iter().all(|m| m.is_none())).map(|p| p.name.clone()).collect();
    // grey models are fine as long as nothing has a colour
    if bare.is_empty() || bare.len() * 2 > parts.len() {
        return;
    }
    let list = if bare.len() > 6 { format!("{} and {} more", bare[..6].join(", "), bare.len() - 6) } else { bare.join(", ") };
    out.push(Finding { kind: "material", weight: 1, objects: bare.clone(), text: format!("no material: {list}"), fix: json!({ "op": "material.add", "params": { "color": "#b8a590", "objects": bare } }) });
}

fn expression(s: &Session, out: &mut Vec<Finding>) {
    const FACES: &[&str] = &["smile", "happy", "sad", "angry", "surprise", "surprised", "frown", "joy", "grin", "laugh", "fear"];
    for (n, o) in &s.doc.objects {
        let ObjectData::Mesh(m) = &o.data else { continue };
        let Some(m) = s.doc.meshes.get(m) else { continue };
        let Some(k) = m.shape_keys.iter().map(|k| k.name.clone()).find(|k| words(k).iter().any(|w| FACES.contains(&&**w))) else { continue };
        let moving = o.animation.action.is_some() || !o.animation.drivers.is_empty();
        if !moving && o.shape_keys.values().all(|v| v.abs() < 0.02) {
            out.push(Finding { kind: "expression", weight: 1, objects: vec![n.clone()], text: format!("the face of \"{n}\" has no expression"), fix: json!({ "op": "prop.set", "params": { "name": n, "path": format!("shape_keys[{k:?}]"), "value": 0.6 } }) });
        }
    }
}

const W: u32 = 192;
fn picture(s: &mut Session, parts: &[Solid], things: &[Thing], owner: &[usize], ground: &[bool], wanted: &dyn Fn(&str) -> bool, out: &mut Vec<Finding>) -> Result<()> {
    let mut e = (*s.eval()).clone();
    let Some(cam) = e.camera.clone() else {
        if wanted("camera") {
            out.push(Finding { kind: "camera", weight: 2, objects: vec![], text: "there is no camera".into(), fix: json!({ "op": "camera.frame", "params": { "direction": "three_quarter" } }) });
        }
        return Ok(());
    };
    let r = &e.scene.render;
    let h = (W as f32 * r.resolution_y as f32 / r.resolution_x.max(1) as f32).round().clamp(48.0, 512.0) as u32;
    // what is where in the picture
    let back = (cam.projection(W, h) * cam.view()).inverse();
    let ray = |x: f32, y: f32| {
        let p = |z: f32| back.project_point3(vec3(x * 2.0 - 1.0, 1.0 - y * 2.0, z));
        let (a, b) = (p(0.0), p(0.9));
        (a, (b - a).normalize_or(Vec3::NEG_Z))
    };
    use rayon::prelude::*;
    let far = 1e7;
    let hit = |o: Vec3, d: Vec3, of: &dyn Fn(usize) -> bool| {
        let mut best = (far, usize::MAX);
        for (i, p) in parts.iter().enumerate() {
            if of(i) && let Some((t, ..)) = p.ray(o, d, best.0) {
                best = (t, i);
            }
        }
        best.1
    };
    let map: Vec<usize> = (0..W * h)
        .into_par_iter()
        .map(|i| {
            let (o, d) = ray((i % W) as f32 / W as f32 + 0.5 / W as f32, (i / W) as f32 / h as f32 + 0.5 / h as f32);
            hit(o, d, &|_| true)
        })
        .collect();
    let mut seen = vec![0usize; things.len()];
    let mut score = vec![0f32; things.len()];
    for (i, p) in map.iter().enumerate().filter(|x| *x.1 != usize::MAX) {
        let (x, y) = ((i as u32 % W) as f32 / W as f32 - 0.5, (i as u32 / W) as f32 / h as f32 - 0.5);
        seen[owner[*p]] += 1;
        score[owner[*p]] += 1.0 - (x * x + y * y).sqrt();
    }
    const ACTORS: &[&str] = &["character", "hero", "person", "man", "woman", "boy", "girl", "cat", "dog", "robot", "monster", "dragon", "human", "child", "body"];
    // where each thing would be without the others
    let place = |t: &Thing| {
        let (mut n, mut left, mut right, mut top, mut bottom, mut behind) = (0, 0, 0, 0, 0, 0);
        for p in &t.parts {
            for v in parts[*p].points().step_by(3) {
                let q = cam.project(v, W, h);
                n += 1;
                if q.z <= 0.0 {
                    behind += 1;
                } else {
                    left += (q.x < 0.0) as usize;
                    right += (q.x > 1.0) as usize;
                    bottom += (q.y < 0.0) as usize;
                    top += (q.y > 1.0) as usize;
                }
            }
        }
        [left, right, top, bottom, behind].map(|x| x as f32 / n.max(1) as f32)
    };
    let main = (0..things.len()).filter(|i| !ground[*i]).max_by(|a, b| {
        let f = |i: usize| score[i] * if things[i].is(ACTORS) { 3.0 } else { 1.0 };
        f(*a).total_cmp(&f(*b))
    });
    let mut subject = None;
    if let Some(m) = main {
        let t = &things[m];
        if seen[m] == 0 {
            if wanted("camera") {
                out.push(Finding { kind: "camera", weight: 3, objects: vec![cam.object.to_string()], text: "the camera sees none of the objects".into(), fix: json!({ "op": "camera.frame", "params": { "direction": "three_quarter" } }) });
            }
        } else {
            subject = Some(m);
        }
        let candidates: Vec<usize> = (0..things.len()).filter(|i| !ground[*i] && (Some(*i) == subject || things[*i].is(ACTORS))).collect();
        for i in candidates.into_iter().filter(|_| wanted("camera") && subject.is_some()) {
            let t = &things[i];
            let [l, r, top, bottom, behind] = place(t);
            let all = json!([t.name]);
            // people may be cut below, not above
            let out_of = l + r + top + behind + if t.is(ACTORS) { 0.0 } else { bottom };
            let sides: Vec<&str> = [(l, "left"), (r, "right"), (top, "top"), (bottom, "bottom")].iter().filter(|x| x.0 > 0.02).map(|x| x.1).collect();
            if seen[i] == 0 && l.max(r).max(top).max(bottom).max(behind) > 0.9 {
                out.push(Finding { kind: "camera", weight: 2, objects: vec![t.name.clone()], text: format!("\"{}\" is not in the picture", t.name), fix: json!({ "op": "camera.frame", "params": {} }) });
            } else if out_of > 0.12 && (Some(i) == subject || top > 0.05) {
                out.push(Finding { kind: "camera", weight: if out_of > 0.3 { 3 } else { 2 }, objects: vec![t.name.clone()], text: format!("\"{}\" is cut off at the {} of the picture ({:.0} % is outside)", t.name, sides.join(" and "), (out_of * 100.0).min(100.0)), fix: json!({ "op": "camera.frame", "params": { "objects": all } }) });
            } else {
                // how much of it do others cover?
                let own = |k: usize| owner[k] == i;
                let cells: Vec<u32> = (0..W * h).step_by(5).collect();
                let whole: Vec<(u32, usize)> = cells.into_par_iter().filter_map(|c| {
                    let (o, d) = ray((c % W) as f32 / W as f32 + 0.5 / W as f32, (c / W) as f32 / h as f32 + 0.5 / h as f32);
                    (hit(o, d, &own) != usize::MAX).then(|| (c, map[c as usize]))
                }).collect();
                let hidden: Vec<usize> = whole.iter().filter(|(_, m)| *m != usize::MAX && owner[*m] != i).map(|x| owner[x.1]).collect();
                if whole.len() > 12 && hidden.len() * 100 > whole.len() * 65 {
                    let mut by: HashMap<usize, usize> = HashMap::new();
                    hidden.iter().for_each(|h| *by.entry(*h).or_default() += 1);
                    let who = by.into_iter().max_by_key(|x| x.1).unwrap().0;
                    // from where is it seen best?
                    let c = t.bounds.center();
                    let far = (Vec3::from(cam.transform.translation) - c).length().max(t.bounds.size().length());
                    let views = [("front", vec3(0.0, -1.0, 0.15)), ("three_quarter", vec3(0.7, -1.0, 0.45)), ("three_quarter_left", vec3(-0.7, -1.0, 0.45)), ("left", vec3(-1.0, 0.0, 0.15)), ("right", vec3(1.0, 0.0, 0.15)), ("back", vec3(0.0, 1.0, 0.15)), ("high", vec3(0.0, -0.8, 1.0))];
                    let free = |d: Vec3| {
                        let from = c + d.normalize() * far;
                        t.parts.iter().flat_map(|p| parts[*p].points().step_by(37)).filter(|v| { let q = *v + (from - *v) * 1e-3; let k = hit(q, (from - q).normalize_or(Vec3::Z), &|k| owner[k] != i); k == usize::MAX }).count()
                    };
                    let best = views.iter().max_by_key(|v| free(v.1)).unwrap().0;
                    out.push(Finding { kind: "camera", weight: 2, objects: vec![t.name.clone(), things[who].name.clone()], text: format!("\"{}\" is mostly hidden behind \"{}\"", t.name, things[who].name), fix: json!({ "op": "camera.frame", "params": { "objects": all, "direction": best } }) });
                }
            }
        }
        if subject == Some(m) && wanted("camera") && (seen[m] as f32) < 0.004 * (W * h) as f32 && things.len() < 12 && s.doc.objects.values().all(|o| o.instance_collection.is_none()) {
            out.push(Finding { kind: "camera", weight: 1, objects: vec![t.name.clone()], text: format!("\"{}\" is tiny in the picture", t.name), fix: json!({ "op": "camera.frame", "params": { "objects": [t.name] } }) });
        }
    }
    if !wanted("light") && !wanted("contrast") {
        return Ok(());
    }
    let sc = std::sync::Arc::make_mut(&mut e.scene);
    let r = &mut sc.render;
    (r.resolution_x, r.resolution_y, r.resolution_percentage, r.samples) = (W, h, 100, 24);
    (r.use_motion_blur, r.use_denoising, r.film_transparent) = (false, true, false);
    let img = match s.renderer().and_then(|r| r.picture(&e)) {
        Ok(i) => i,
        Err(e) => {
            s.note(format!("no picture could be made, so light and contrast were not checked: {e}"));
            return Ok(());
        }
    };
    let light = |i: usize| {
        let p = img.get_pixel(i as u32 % W, i as u32 / W);
        oklab([p[0], p[1], p[2]].map(|c| color::srgb_to_linear(c as f32 / 255.0)))
    };
    let on: Vec<usize> = (0..map.len()).filter(|i| map[*i] != usize::MAX).collect();
    if on.is_empty() {
        return Ok(());
    }
    if wanted("light") {
        let mut l: Vec<f32> = on.iter().map(|i| light(*i)[0]).collect();
        l.sort_by(f32::total_cmp);
        let at = |q: f32| l[((l.len() - 1) as f32 * q) as usize];
        let exposure = s.doc.scene.view.exposure;
        if at(0.95) < 0.36 {
            let stops = 3.0 * (0.62f32 / at(0.95).max(0.02)).log2();
            // more than that is no matter of exposure
            let fix = if e.lights.is_empty() || stops > 5.0 { json!({ "op": "light.rig", "params": { "preset": "three_point" } }) } else { json!({ "op": "prop.set", "params": { "kind": "scene", "path": "view.exposure", "value": num(exposure + stops) } }) };
            out.push(Finding { kind: "light", weight: if at(0.95) < 0.22 { 3 } else { 2 }, objects: vec![], text: if e.lights.is_empty() { "the picture is almost black: there is no light".into() } else { "the picture is very dark".into() }, fix });
        }
        let burnt = on.iter().filter(|i| { let p = img.get_pixel(**i as u32 % W, **i as u32 / W); p[0].min(p[1]).min(p[2]) >= 250 }).count();
        if burnt as f32 > on.len() as f32 * 0.18 {
            out.push(Finding { kind: "light", weight: 2, objects: vec![], text: format!("{:.0} % of the objects in the picture is burnt out to white", burnt as f32 / on.len() as f32 * 100.0), fix: json!({ "op": "prop.set", "params": { "kind": "scene", "path": "view.exposure", "value": num(exposure - 1.5) } }) });
        }
    }
    if let (true, Some(m)) = (wanted("contrast"), subject) {
        // along its outline, inside against outside
        let mut diff = vec![];
        for y in 2..h as i32 - 2 {
            for x in 2..W as i32 - 2 {
                let at = |x: i32, y: i32| (y as u32 * W + x as u32) as usize;
                let mine = |i: usize| map[i] != usize::MAX && owner[map[i]] == m;
                for (dx, dy) in [(2, 0), (0, 2)] {
                    let (a, b) = (at(x, y), at(x + dx, y + dy));
                    if x + dx < W as i32 && y + dy < h as i32 && mine(a) != mine(b) {
                        let (p, q) = (light(a), light(b));
                        diff.push(((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt());
                    }
                }
            }
        }
        diff.sort_by(f32::total_cmp);
        if diff.len() > 30 && diff[diff.len() * 3 / 4] < 0.045 {
            let t = &things[m];
            out.push(Finding { kind: "contrast", weight: 2, objects: vec![t.name.clone()], text: format!("\"{}\" hardly stands out from what is behind it", t.name), fix: json!({ "op": "light.rig", "params": { "preset": "rim", "target": [t.name], "keep": true, "world": false } }) });
        }
    }
    Ok(())
}

pub(crate) fn register(r: &mut Registry) {
    r.op("scene.check", check);
}
