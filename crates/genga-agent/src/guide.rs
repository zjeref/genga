//! Help for agents: guides, operators with examples, search.

use genga_core::*;
use genga_ops::{OpDef, expected, registry};
use std::sync::OnceLock;

/// Name, one line, text.
pub const GUIDES: [(&str, &str, &str); 17] = [
    ("start", "the way of working, units, axes, names, files", include_str!("../../../docs/agent/start.md")),
    ("modeling", "shapes, layout, editing meshes, modifiers, copies", include_str!("../../../docs/agent/modeling.md")),
    ("assets", "ready-made parametric things, clay modelling, variants, versions, changing earlier steps, checking", include_str!("../../../docs/agent/assets.md")),
    ("props", "finished game assets: props, wear, moving parts, building kits and rooms for Godot", include_str!("../../../docs/agent/props.md")),
    ("nature", "trees, plants, rocks, ground and whole places for Godot, grown from a few numbers", include_str!("../../../docs/agent/nature.md")),
    ("materials", "colours, presets, textures, node trees", include_str!("../../../docs/agent/materials.md")),
    ("light-camera", "light, sky, camera, composition, render settings", include_str!("../../../docs/agent/light-camera.md")),
    ("animation", "keyframes, paths, cycles, physics, checking motion", include_str!("../../../docs/agent/animation.md")),
    ("story", "from a story with pictures, or from a manga, to an anime film: the whole way", include_str!("../../../docs/agent/story.md")),
    ("anime", "cel shading, outlines, characters, painted skies", include_str!("../../../docs/agent/anime.md")),
    ("script", "a whole film from text in one call: film.plan, every kind of line", include_str!("../../../docs/agent/script.md")),
    ("acting", "walking, gestures, poses, speech with lips, feelings, things in hands", include_str!("../../../docs/agent/acting.md")),
    ("film", "shots, cuts, sound, subtitles, video files", include_str!("../../../docs/agent/film.md")),
    ("python", "bpy scripts and when to use them", include_str!("../../../docs/agent/python.md")),
    ("recipes", "complete small jobs from the first to the last call", include_str!("../../../docs/agent/recipes.md")),
    ("programs", "what you know from ZBrush, Substance Painter, Marmoset, Maya, Houdini, Nuke, DaVinci Resolve, and its call here", include_str!("../../../docs/agent/programs.md")),
    ("troubleshooting", "black pictures, things in the wrong place, slow renders", include_str!("../../../docs/agent/troubleshooting.md")),
];
/// The skill for Claude Code.
pub const SKILL: &str = include_str!("../../../skills/genga/SKILL.md");
/// The skill for films out of stories and manga.
pub const STORY_SKILL: &str = include_str!("../../../skills/genga-story/SKILL.md");

fn examples() -> &'static serde_json::Map<String, Value> {
    static E: OnceLock<serde_json::Map<String, Value>> = OnceLock::new();
    E.get_or_init(|| serde_json::from_str(include_str!("../../../docs/agent/examples.json")).expect("docs/agent/examples.json"))
}
/// A call that works in a scene with an object "Cube", "Camera" and "Light".
pub fn example(op: &str) -> Option<&'static Value> {
    examples().get(op)
}

/// "topic" or "topic#part of a heading".
pub fn topic(name: &str) -> Result<String> {
    let (t, part) = name.split_once(['#', '/', '>']).map_or((name, None), |(a, b)| (a.trim(), Some(b.trim())));
    let key = t.trim().to_lowercase().trim_end_matches(".md").replace([' ', '_'], "-");
    let hit = GUIDES.iter().find(|g| g.0 == key).or_else(|| GUIDES.iter().find(|g| key.len() > 3 && (g.0.contains(&key) || g.0.split('-').any(|w| key.contains(w)))));
    let Some((name, _, text)) = hit else { return Err(Error::not_found("guide", t, GUIDES.iter().map(|g| g.0))) };
    let Some(part) = part else { return Ok(text.to_string()) };
    let all = sections(text);
    let want = part.to_lowercase();
    match all.iter().find(|s| s.0.to_lowercase().contains(&want)) {
        Some(s) => Ok(format!("## {}\n{}", s.0, s.1)),
        None => Err(Error::not_found(&format!("part in the guide {name}"), part, all.iter().map(|s| s.0))),
    }
}
/// (heading, text below it) for every "## ".
fn sections(text: &str) -> Vec<(&str, &str)> {
    text.split("\n## ").skip(1).map(|s| s.split_once('\n').unwrap_or((s, ""))).collect()
}

/// `{name*, other?}`: required ones first.
fn signature(d: &OpDef) -> String {
    let p: Vec<String> = d.params().iter().map(|(n, _, need)| if *need { n.to_string() } else { format!("{n}?") }).collect();
    format!("{} {{{}}}", d.name, p.join(", "))
}
/// Everything about one operator.
pub fn operator(d: &OpDef) -> String {
    let mut out = format!("{}: {}\n", d.name, d.doc.replace("\n\n", "\n"));
    if d.params().is_empty() {
        out.push_str("No parameters.\n");
    }
    for (n, s, need) in d.params() {
        let about = s["description"].as_str().unwrap_or("");
        let kind = expected(s);
        let kind = if kind == "a value" && !about.is_empty() { String::new() } else if about.is_empty() { kind } else { format!("{kind}. ") };
        out.push_str(&format!("  {n}{}: {kind}{about}\n", if need { " (required)" } else { "" }));
    }
    if d.name == "object.add" {
        out.push_str(shapes());
    }
    if let Some(e) = example(d.name) {
        let mut e = e.as_object().cloned().unwrap_or_default();
        e.shift_insert(0, "op".into(), json!(d.name));
        out.push_str(&format!("Example: {}\n", file::compact(&Value::Object(e))));
    }
    out
}
fn shapes() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    S.get_or_init(|| {
        let line = |n: &str| {
            let v = serde_json::to_value(Primitive::from_name(n).ok()?).ok()?;
            let p: Vec<String> = v.as_object()?.iter().filter(|(k, _)| *k != "shape").map(|(k, v)| format!("{k} {}", file::compact(v))).collect();
            Some(format!("  {n}: {}", p.join(", ")))
        };
        let all: Vec<String> = ["cube", "sphere", "ico_sphere", "cylinder", "cone", "torus", "plane", "grid", "circle", "capsule", "rounded_box", "monkey"].iter().filter_map(|n| line(n)).collect();
        format!("Settings of the shapes (`params`) and their defaults:\n{}\n", all.join("\n"))
    })
}

/// All operators by subject, and the guides.
pub fn overview() -> String {
    let mut by: IndexMap<&str, Vec<&str>> = IndexMap::new();
    for d in registry().iter() {
        let (a, b) = d.name.split_once('.').unwrap_or((d.name, ""));
        by.entry(a).or_default().push(b);
    }
    let ops: Vec<String> = by.iter().map(|(d, v)| format!("{d}: {}", v.join(", "))).collect();
    let guides: Vec<String> = GUIDES.iter().map(|g| format!("{}: {}", g.0, g.1)).collect();
    format!("Operators (subject: verbs; \"object: add\" is object.add). genga_help {{\"operator\": \"object.add\"}} shows parameters and an example.\n{}\n\nGuides, genga_help {{\"topic\": \"start\"}}:\n{}", ops.join("\n"), guides.join("\n"))
}
/// The whole reference as Markdown, for `genga help --all`.
pub fn reference() -> String {
    let mut out = String::from("# Genga operators\n\nMade by `genga help --all` from the program itself. Angles in degrees, sizes in metres, frames in frames.\n");
    let mut domain = "";
    for d in registry().iter() {
        let own = d.name.split('.').next().unwrap_or("");
        if own != domain {
            out.push_str(&format!("\n## {own}\n"));
            domain = own;
        }
        out.push_str(&format!("\n### {}\n{}\n", d.name, d.doc));
        for (n, s, need) in d.params() {
            let about = s["description"].as_str().unwrap_or("");
            out.push_str(&format!("- `{n}`{} {}{}{about}\n", if need { " **required**" } else { "" }, expected(s), if about.is_empty() { "" } else { ": " }));
        }
        if let Some(e) = example(d.name) {
            out.push_str(&format!("\n```json\n{}\n```\n", file::compact(e)));
        }
    }
    out
}

/// Words that mean the same here.
const SAME: &[&[&str]] = &[
    &["move", "translate", "position", "shift", "transform", "location"],
    &["rotate", "turn", "spin", "rotation", "transform", "orient"],
    &["scale", "resize", "size", "bigger", "smaller", "transform"],
    &["delete", "remove", "erase", "clear"],
    &["copy", "duplicate", "clone", "instance", "repeat", "array", "copies"],
    &["bevel", "chamfer", "round", "fillet"],
    &["cut", "loop_cut", "slice", "bisect", "knife", "boolean", "hole"],
    &["boolean", "subtract", "union", "intersect", "difference", "hole"],
    &["colour", "color", "paint", "material", "tint"],
    &["texture", "image", "picture", "photo", "map"],
    &["glow", "emission", "neon", "emissive", "light"],
    &["light", "lamp", "lighting", "bulb", "rig"],
    &["sky", "background", "environment", "world", "hdri", "panorama"],
    &["fog", "mist", "haze"],
    &["camera", "shot", "angle", "view", "framing", "frame"],
    &["blur", "focus", "depth", "dof", "bokeh"],
    &["animate", "animation", "keyframe", "key", "motion", "anim"],
    &["loop", "cycle", "repeat"],
    &["physics", "rigidbody", "gravity", "fall", "collision", "simulate"],
    &["cloth", "fabric", "flag", "curtain"],
    &["particles", "sparks", "snow", "rain", "smoke", "hair", "grass", "scatter"],
    &["skeleton", "armature", "bones", "rig", "bone"],
    &["pose", "gesture", "ik", "reach"],
    &["face", "expression", "smile", "blink", "shape_key", "lipsync", "mouth"],
    &["character", "person", "human", "avatar", "vrm"],
    &["anime", "toon", "cel", "cartoon", "manga"],
    &["outline", "ink", "line", "lines"],
    &["text", "letters", "title", "logo", "font", "words"],
    &["subtitle", "caption", "titles"],
    &["film", "video", "movie", "mp4", "export"],
    &["sound", "music", "audio", "voice"],
    &["render", "still", "picture", "image"],
    &["save", "store", "file"],
    &["load", "open", "import", "read"],
    &["export", "write", "glb", "fbx", "obj"],
    &["ground", "floor", "drop", "land"],
    &["align", "line", "arrange", "distribute", "space", "grid", "row"],
    &["stack", "on", "top", "place"],
    &["circle", "ring", "around", "radial"],
    &["group", "collection", "folder", "layer"],
    &["parent", "attach", "child", "follow", "hierarchy"],
    &["follow", "track", "constraint", "look_at", "path"],
    &["smooth", "shade", "subdivide", "subdivision", "soft"],
    &["pipe", "tube", "cable", "wire", "rope", "curve", "rail"],
    &["undo", "revert", "back"],
    &["measure", "distance", "dimension", "overlap", "intersect"],
    &["uv", "unwrap", "seam"],
    &["sculpt", "brush", "push", "terrain", "mountain", "displace"],
    &["wood", "metal", "glass", "preset", "presets", "stone"],
    &["water", "sea", "ocean", "lake", "river", "pond"],
    &["sunset", "dusk", "dawn", "evening", "sunrise", "morning", "sky", "sun"],
    &["orbit", "planet", "revolve", "circle", "parent"],
    // the words of other programs
    &["alpha", "alphas", "stamp", "imprint", "emboss", "relief", "greeble"],
    &["polygroup", "polygroups", "face_groups", "face_group"],
    &["dynamesh", "zremesher", "remesh", "retopology", "retopo", "quads"],
    &["sculpt", "zbrush", "levels", "multires", "subdivision"],
    &["weld", "hose", "chain", "bolts", "bolt", "screws", "track", "along", "belt", "cable"],
    &["mask", "masks", "generator", "substance", "layers", "layer", "decal"],
    &["wear", "edge", "scratches", "dirt", "rust", "weathering", "used"],
    &["bake", "curvature", "texel", "density"],
    &["marmoset", "viewer", "web", "website", "browser", "html", "webgl", "web_page", "share"],
    &["turntable", "showcase", "spin"],
    &["mechanism", "hinge", "piston", "hydraulic", "gear", "gears", "wheel", "slide", "machine", "maya"],
    &["collide", "clash", "floating", "loose", "check_parts", "interference"],
    &["fracture", "shatter", "voronoi", "break", "destruction", "destroy", "explode", "houdini", "debris"],
    &["greenscreen", "bluescreen", "chroma", "keying", "keylight", "key", "screen", "spill"],
    &["cryptomatte", "cutout", "matte", "pass", "passes", "aov", "nuke", "compositing", "composite", "comp", "merge"],
    &["grade", "grading", "lut", "cube", "wheels", "lift", "gamma", "gain", "curves", "davinci", "resolve", "contrast", "saturation", "correction"],
    &["scopes", "waveform", "vectorscope", "histogram", "parade"],
    &["blend", "blender"],
];

/// Material presets: name and what they look like.
fn presets() -> &'static [(String, String)] {
    static P: OnceLock<Vec<(String, String)>> = OnceLock::new();
    P.get_or_init(|| {
        let r = genga_ops::Session::with(Doc::empty()).call("material.presets", json!({})).map(|r| r.result).unwrap_or_default();
        // "clear water with small waves (#e8fbff)"
        r.as_object().into_iter().flatten().map(|(n, v)| (n.clone(), v.as_str().unwrap_or("").split(" (#").next().unwrap_or("").to_lowercase())).collect()
    })
}

/// The best operators and guide parts for some words.
pub fn search(query: &str) -> String {
    let stop = ["a", "an", "the", "to", "of", "in", "with", "and", "for", "how", "do", "i", "my", "make", "something", "object", "objects", "is", "it", "on", "add", "set", "create", "can", "by", "at", "from", "into", "as", "be", "so", "that", "this", "want", "need", "put", "get", "one", "some", "like", "me", "we", "or", "are", "its"];
    let all: Vec<String> = query.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '_' && c != '.').filter(|w| w.len() > 1).map(String::from).collect();
    let mut words: Vec<&str> = all.iter().map(|s| &**s).filter(|w| !stop.contains(w)).collect();
    if words.is_empty() {
        words = all.iter().map(|s| &**s).collect();
    }
    // every word with its relatives, which count less
    let stem = |w: &str| w.strip_suffix("ing").or(w.strip_suffix("es")).or(w.strip_suffix('s')).filter(|s| s.len() > 2).unwrap_or(w).to_string();
    let wanted: Vec<Vec<(String, f32)>> = words
        .iter()
        .map(|w| {
            let mut v = vec![(stem(w), 1.0)];
            for s in SAME.iter().filter(|s| s.iter().any(|x| x == w || stem(x) == stem(w))) {
                v.extend(s.iter().map(|x| (stem(x), 0.45)));
            }
            v
        })
        .collect();
    let has = |text: &str, w: &str| text.split(|c: char| !c.is_alphanumeric()).any(|t| t == w || (w.len() > 3 && t.starts_with(w)));
    let score = |fields: &[(&str, f32)]| -> f32 {
        wanted.iter().map(|v| v.iter().map(|(w, k)| k * fields.iter().filter(|(t, _)| has(t, w)).map(|f| f.1).sum::<f32>()).fold(0.0, f32::max)).sum()
    };
    let mut ops: Vec<(f32, &OpDef)> = registry()
        .iter()
        .map(|d| {
            let (doc, params) = (d.doc.to_lowercase(), d.params().iter().map(|(n, s, _)| format!("{n} {}", s["description"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(" ").to_lowercase());
            (score(&[(&d.name.to_lowercase(), 6.0), (&d.summary().to_lowercase(), 3.0), (&doc, 1.0), (&params, 1.0)]), d)
        })
        .filter(|h| h.0 >= 1.0)
        .collect();
    ops.sort_by(|a, b| b.0.total_cmp(&a.0));
    let best = ops.first().map_or(0.0, |o| o.0);
    let ops: Vec<String> = ops.iter().take_while(|o| o.0 >= best * 0.35).take(10).map(|(_, d)| format!("{}\n    {}", signature(d), d.summary())).collect();
    let mut parts: Vec<(f32, String)> = vec![];
    for (name, _, text) in GUIDES {
        for (h, body) in sections(text) {
            let s = score(&[(&h.to_lowercase(), 5.0), (name, 2.0), (&body.to_lowercase(), 1.0)]);
            if s >= 3.0 {
                parts.push((s, format!("{name}#{h}")));
            }
        }
    }
    parts.sort_by(|a, b| b.0.total_cmp(&a.0));
    let parts: Vec<String> = parts.into_iter().take(5).map(|p| format!("{{\"topic\": \"{}\"}}", p.1)).collect();
    let presets: Vec<String> = {
        let mut v: Vec<(f32, String)> = presets().iter().map(|(n, about)| (score(&[(&n.replace('_', " "), 3.0), (about, 1.0)]), format!("{n} ({about})"))).filter(|p| p.0 >= 1.0).collect();
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        v.into_iter().take(5).map(|p| p.1).collect()
    };
    if ops.is_empty() && parts.is_empty() && presets.is_empty() {
        return format!("Nothing found for \"{query}\". Try other words, or genga_help without parameters for the list of everything.");
    }
    let mut out = String::new();
    if !ops.is_empty() {
        out.push_str(&format!("Operators (? = optional; genga_help {{\"operator\": ..}} explains the parameters):\n{}\n", ops.join("\n")));
    }
    if !presets.is_empty() {
        out.push_str(&format!("Presets for material.add: {}\n", presets.join(", ")));
    }
    if !parts.is_empty() {
        out.push_str(&format!("Guides, genga_help with: {}\n", parts.join(", ")));
    }
    out
}
