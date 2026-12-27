//! What `asset.check` found, told to a person: one line for each subject, the worst first. The exact words with
//! their numbers and names stay in `details`, for the tooltip.

use super::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub check: String,
    pub text: String,
    /// what asset.check calls it, as asset.repair takes it
    pub checks: Vec<String>,
    /// what the check said
    pub details: Vec<String>,
    /// the calls that repair it, each once
    pub fixes: Vec<Value>,
}

/// The order in which the repairs work: the shape first, then what hangs on it.
const ORDER: [&str; 14] = [
    "object.apply", "object.transform", "mesh.normals", "mesh.repair", "mesh.retopo", "mesh.uv_unwrap", "mesh.bake", "object.origin", "place.drop", "asset.finish", "asset.rig", "asset.move", "mesh.lod", "",
];
/// From what ruins the asset to what only costs a little.
const WORST: [&str; 19] = [
    "skeleton", "moves", "textures", "size", "holes", "held", "weights", "floating", "forward", "ground", "pivot", "loop", "feet", "stiff", "through", "faces", "material", "lighter_copies", "crumbs",
];

/// "Skirt10_2" -> "skirt", "LeftUpperLeg" -> "upper leg", "tail2" -> "tail"
fn part(bone: &str) -> String {
    let mut out = String::new();
    for (i, c) in bone.trim_matches('"').trim_end_matches(".L").trim_end_matches(".R").chars().enumerate() {
        if c.is_ascii_digit() || matches!(c, '_' | '.' | ' ' | '-') {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            if c.is_uppercase() && i > 0 && !out.ends_with(' ') {
                out.push(' ');
            }
            out.extend(c.to_lowercase());
        }
    }
    let words: Vec<&str> = out.split_whitespace().filter(|w| !["left", "right"].contains(w)).collect();
    words.join(" ")
}
/// "walk", "walk and run", "walk, run and idle"
fn and(list: &[String]) -> String {
    match list {
        [] => String::new(),
        [a] => a.clone(),
        [a @ .., z] => format!("{} and {z}", a.join(", ")),
    }
}
fn first_up(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}
fn add(list: &mut Vec<String>, s: String) {
    if !s.is_empty() && !list.contains(&s) {
        list.push(s);
    }
}

/// `moves`: the names of the moves. `own`: a figure or thing that Genga built itself. How its mesh is put together
/// is meant to be so; it is not cleaned again.
pub fn told(wrong: &[Value], moves: &[String], own: bool) -> Vec<Line> {
    struct Group<'a> {
        check: &'a str,
        texts: Vec<&'a str>,
        moves: Vec<String>,
        parts: Vec<String>,
        line: Line,
    }
    let mut groups: Vec<Group> = vec![];
    for w in wrong {
        let raw = w["text"].as_str().unwrap_or_default();
        let (mv, text) = match raw.split_once(": ") {
            Some((m, rest)) if moves.iter().any(|x| x == m) => (Some(m), rest),
            _ => (None, raw),
        };
        let check = match w["check"].as_str().unwrap_or_default() {
            "hidden" => "crumbs",
            // sliding on the ground and sinking into it are two things
            "feet" if text.contains("into the ground") => "sinks",
            "moves" if mv.is_some() => "still",
            c => c,
        };
        let check = if own && matches!(check, "holes" | "crumbs" | "floating") { "own" } else { check };
        let g = match groups.iter().position(|g| g.check == check) {
            Some(k) => &mut groups[k],
            None => {
                groups.push(Group { check, texts: vec![], moves: vec![], parts: vec![], line: Line { check: check.into(), text: String::new(), checks: vec![], details: vec![], fixes: vec![] } });
                groups.last_mut().unwrap()
            }
        };
        g.texts.push(text);
        add(&mut g.line.checks, w["check"].as_str().unwrap_or_default().into());
        if let Some(m) = mv {
            add(&mut g.moves, meta::title(m).to_lowercase());
        }
        if check == "loop" {
            add(&mut g.parts, text.split_once("again: ").and_then(|t| t.1.split_once(" is turned")).map(|t| part(t.0)).unwrap_or_default());
        } else if check == "through" {
            add(&mut g.parts, text.split_once(" goes ").map(|t| part(t.0)).unwrap_or_default());
        } else if check == "stiff" {
            add(&mut g.parts, text.split_once(" bends").map(|t| part(t.0)).unwrap_or_default());
        }
        g.line.details.push(match mv {
            Some(m) => format!("{}: {text}", meta::title(m)),
            None => first_up(text),
        });
        if check != "own" && w["fix"]["op"].is_string() && !g.line.fixes.contains(&w["fix"]) {
            g.line.fixes.push(w["fix"].clone());
        }
    }
    for g in &mut groups {
        let many = g.moves.len() > 1;
        let s = if many { "" } else { "s" };
        let (m, p) = (and(&g.moves), and(&g.parts));
        g.line.text = first_up(&match g.check {
            "loop" => {
                // the largest turn that is left at the end
                let most = g.texts.iter().filter_map(|t| t.split_once(" by ")?.1.split(' ').next()?.parse::<f32>().ok()).fold(0.0, f32::max);
                let a_little = if most < 20.0 { " a little" } else { "" };
                format!("{m} jump{s}{a_little} when {} repeat{s}{}", if many { "they" } else { "it" }, if p.is_empty() { String::new() } else { format!(": the {p}") })
            }
            "feet" => format!("a foot slides on the ground in {m}"),
            "sinks" => format!("{m} go{} into the ground", if many { "" } else { "es" }),
            "through" if !p.is_empty() => format!("the {p} go{} into the body in {m}", if g.parts.len() > 1 { "" } else { "es" }),
            "still" => format!("nothing moves in {m}"),
            "stiff" => format!("hard parts bend{}{}", if p.is_empty() { "" } else { ": the " }, p),
            "weights" => "the skin does not follow the skeleton everywhere".into(),
            "holes" => "one can see into it through holes".into(),
            "floating" => "some parts do not touch the rest".into(),
            "crumbs" => "small loose or hidden pieces cost triangles".into(),
            "textures" if g.texts.len() > 1 => "its textures are not in order".into(),
            "material" => "it has several materials, one is drawn faster".into(),
            "faces" => "it has more triangles than wanted".into(),
            "size" if g.texts[0].contains("is scaled by") => "it is scaled, which upsets skeletons and physics".into(),
            "pivot" => "it turns around a point beside its middle".into(),
            "ground" => "it does not stand exactly on the ground".into(),
            "lighter_copies" => "it has no lighter copies for the distance".into(),
            "own" => format!("it is built of open and loose pieces, as {NAME} makes its figures"),
            _ => g.texts[0].to_string(),
        });
        g.line.fixes = in_order(&g.line.fixes);
    }
    let place = |c: &str| WORST.iter().position(|x| *x == c).unwrap_or(match c {
        "still" => 1,
        "sinks" => 12,
        "own" => 99,
        _ => 50,
    });
    groups.sort_by_key(|g| place(g.check));
    groups.into_iter().map(|g| g.line).collect()
}
/// Each once, and so that none undoes another.
pub fn in_order(fixes: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    for f in fixes {
        // moves of one figure are made in one call
        let same = out.iter().position(|o| o["op"] == f["op"] && o["params"]["object"] == f["params"]["object"] && f["params"]["moves"].is_array() && o["params"]["moves"].is_array());
        if let Some(k) = same {
            for m in f["params"]["moves"].as_array().unwrap() {
                let list = out[k]["params"]["moves"].as_array_mut().unwrap();
                if !list.contains(m) {
                    list.push(m.clone());
                }
            }
        } else if !out.contains(f) {
            out.push(f.clone());
        }
    }
    let place = |f: &Value| ORDER.iter().position(|o| f["op"] == *o).unwrap_or(ORDER.len());
    out.sort_by_key(place);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn w(check: &str, text: &str, op: &str, params: Value) -> Value {
        json!({ "check": check, "text": text, "fix": { "op": op, "params": params } })
    }
    #[test]
    fn many_findings_become_few_lines() {
        let mv = |m: &str| json!({ "object": "Grub", "kind": "human", "moves": [m] });
        let list = [
            w("crumbs", "\"Grub Body\" has 9 tiny loose pieces", "mesh.repair", json!({ "object": "Grub Body" })),
            w("hidden", "\"Grub Body\" has 60 pieces inside that nobody can see; they only cost faces", "mesh.repair", json!({ "object": "Grub Body", "hidden": true })),
            w("loop", "idle: it jumps when it starts again: Skirt4_2 is turned by 0.4 degrees at the end (0.1 at most)", "asset.move", mv("idle")),
            w("loop", "walk: it jumps when it starts again: Skirt1_2 is turned by 13.1 degrees at the end (0.1 at most)", "asset.move", mv("walk")),
            w("feet", "attack_light: a foot slides 2.4 cm while it stands (1 cm at most)", "asset.move", mv("attack_light")),
            w("feet", "die: it goes 3.0 cm into the ground", "asset.move", mv("die")),
            w("skeleton", "it has no skeleton, so it cannot move", "asset.rig", json!({ "object": "Grub Body" })),
        ];
        let moves = ["idle", "walk", "attack_light", "die"].map(String::from);
        let l = told(&list, &moves, false);
        let texts: Vec<&str> = l.iter().map(|l| &*l.text).collect();
        assert_eq!(texts, ["It has no skeleton, so it cannot move", "Idle and walk jump a little when they repeat: the skirt", "A foot slides on the ground in attack light", "Die goes into the ground", "Small loose or hidden pieces cost triangles"]);
        assert_eq!(l[1].details[1], "Walk: it jumps when it starts again: Skirt1_2 is turned by 13.1 degrees at the end (0.1 at most)");
        assert_eq!(l[1].fixes, [json!({ "op": "asset.move", "params": { "object": "Grub", "kind": "human", "moves": ["idle", "walk"] } })], "one call for both moves");
        // all together: the mesh before the skeleton, the skeleton before the moves
        let all = in_order(&l.iter().flat_map(|l| l.fixes.clone()).collect::<Vec<_>>());
        let ops: Vec<&str> = all.iter().map(|f| f["op"].as_str().unwrap()).collect();
        assert_eq!(ops, ["mesh.repair", "mesh.repair", "asset.rig", "asset.move"]);
        // what was built here is not cleaned once more
        let l = told(&list[..3], &moves, true);
        assert_eq!((l.len(), l[1].check.as_str(), l[1].fixes.len(), l[1].details.len()), (2, "own", 0, 2));
    }
    #[test]
    fn words_for_bones() {
        assert_eq!(["Skirt10_2", "LeftUpperLeg", "tail2", "ear.L", "goblin hammer"].map(part), ["skirt", "upper leg", "tail", "ear", "goblin hammer"]);
        assert_eq!(and(&["a", "b", "c"].map(String::from)), "a, b and c");
    }
}
