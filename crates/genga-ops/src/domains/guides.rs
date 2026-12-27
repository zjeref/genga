//! Guide pictures: what a video model needs to draw a shot without inventing the movement.

use super::{act::Stage, film::{looks_same, save_picture}, num, plan, shot};
use crate::*;
use image::RgbaImage;
use genga_anime::motion::{Figure, LEFT, RIGHT, Stance, stances};
use genga_core::*;
use genga_geo::bvh::MeshBvh;
use genga_render::{Renderer, View, post};
use rayon::prelude::*;
use schemars::JsonSchema;
use serde::Deserialize;
use std::{collections::{BTreeMap, HashMap, HashSet}, path::{Path, PathBuf}, sync::Arc};

/// Everything a video model or a painter needs of one shot, as numbered pictures: `plain` (the drawn picture), `place` (the same without people and moving things and without their shadows), `depth` (near = white, one scale for the whole shot), `lines` (white ink on black, with the eyes, brows and mouth that are painted on the face; inside of hair only the big locks are strong), `figure_depth` and `figure_lines` (the same two with nothing of the place in them: for a place that is painted differently from the 3D one), `pose` (OpenPose, 18 points and hands), `mask` (white = the person as far as you see them) and `shadow` (what they throw on the place), plus key pictures in a larger size, camera.json, joints.json and frames.json. With several people or things mask and shadow are folders of their own: mask_Mira, mask_Ken, mask_Watch; what else moves is in mask_moving. The number of pictures is always 4n+1, as video models want it.
///
/// It also measures what spoils such films: a camera that jerks and feet that slide while they stand. Read `camera` and `feet` in the answer and mend the movement first; the video model copies every mistake.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GuideParams {
    /// name of the shot, as in shot.list; default: the whole scene, which then may have no cut
    shot: Option<String>,
    /// instead of `shot`
    frame_start: Option<f32>,
    /// the last one, included
    frame_end: Option<f32>,
    /// folder; default: guides/<shot> next to the document
    path: Option<String>,
    /// default 832; 1664 for a model that looks at a part of the picture
    width: Option<u32>,
    /// default: the shape of the scene, rounded to 16 pixels
    height: Option<u32>,
    /// pictures per second, default 16
    fps: Option<f32>,
    /// how many; 4n+1. Default: as many as fit
    pictures: Option<usize>,
    /// frames of the film that are painted by hand or by a picture model: [1, 49, 97] or {"runs": 1, "bent": 49}. Default: the first and the last picture
    keys: Option<Keys>,
    /// width of the key pictures; default 1664
    key_width: Option<u32>,
    /// default: all characters that are seen
    people: Option<Names>,
    /// things that get a mask of their own: ["Watch"] or several objects as one: {"Watch": ["Watch", "Chain *"]}
    things: Option<Things>,
    /// moving things that belong to the place: water, a flag
    scenery: Option<Names>,
    /// default: all of plain, place, depth, lines, figure_depth, figure_lines, pose, mask, shadow
    sets: Option<Vec<String>>,
    /// metres that are white in `depth`; default: the nearest point of the people in the whole shot
    near: Option<f32>,
    /// metres that are black; default: endless, or nearer when the people would get few greys
    far: Option<f32>,
    /// PATH, FAST, TOON or SOLID; default: as the scene
    engine: Option<String>,
    /// per pixel, for plain and place
    samples: Option<u32>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(untagged, expecting = "expected frames like [1, 49], or names with frames like {\"runs\": 1}")]
enum Keys {
    Frames(Vec<f32>),
    Named(BTreeMap<String, f32>),
}
#[derive(Deserialize, JsonSchema)]
#[serde(untagged, expecting = "expected names of objects like [\"Watch\"], or {\"Watch\": [\"Watch\", \"Chain *\"]}")]
enum Things {
    Each(Names),
    Named(BTreeMap<String, Names>),
}

const SETS: [&str; 9] = ["plain", "place", "depth", "lines", "figure_depth", "figure_lines", "pose", "mask", "shadow"];
/// Samples along each side of a pixel, for soft edges of the drawn sets.
const FINE: usize = 3;
/// Slides are told in pixels of a picture this wide.
const WIDE: f32 = 832.0;
/// More change of the slide than this from one picture to the next is seen as a jerk.
const JERK: f32 = 2.0;

/// Somebody or something with a mask of its own.
struct Group { name: String, objects: HashSet<String> }

fn guides_op(s: &mut Session, p: GuideParams) -> Result<Value> {
    // ---- which moments
    let (a, b) = match &p.shot {
        Some(n) => shot::span(s, n)?,
        None => (s.doc.scene.frame_start as f32, s.doc.scene.frame_end as f32),
    };
    let (a, b) = (p.frame_start.unwrap_or(a), p.frame_end.unwrap_or(b));
    if !(b >= a) { return Err(Error::invalid(format!("the last frame ({b}) lies before the first ({a})"))) }
    let fps = p.fps.unwrap_or(16.0);
    if !(1.0..=120.0).contains(&fps) { return Err(Error::invalid(format!("fps must be 1 to 120, not {fps}; video models want 16 or 24"))) }
    let step = s.doc.scene.fps / fps;
    let fit = ((b - a) / step + 1e-3) as usize + 1;
    let count = match p.pictures {
        None => (fit - 1) / 4 * 4 + 1,
        Some(n) if n % 4 != 1 => return Err(Error::invalid(format!("video models take 4n+1 pictures: {} or {}, not {n}", (n.max(1) - 1) / 4 * 4 + 1, n.div_ceil(4) * 4 + 1))),
        Some(n) if n > fit => return Err(Error::invalid(format!("{n} pictures at {fps} a second need {:.2} s, but these frames last {:.2} s; at most {} fit", (n - 1) as f32 / fps, (b - a) / s.doc.scene.fps, (fit - 1) / 4 * 4 + 1))),
        Some(n) => n,
    };
    let frames: Vec<f32> = (0..count).map(|i| a + i as f32 * step).collect();
    let end = frames[count - 1];
    if s.doc.scene.camera_at(a).is_none() { return Err(Error::invalid("there is no camera; shot.add or camera.add makes one")) }
    if let Some(m) = s.doc.scene.markers.iter().filter(|m| m.camera.is_some() && m.frame > a && m.frame <= end && m.camera.as_deref() != s.doc.scene.camera_at(a)).map(|m| m.frame).reduce(f32::min) {
        return Err(Error::invalid(format!("there is a cut at frame {m}; make every shot on its own: \"shot\" (names in shot.list), or frame_start and frame_end")));
    }

    // ---- how large, how drawn
    let shape = { let (w, h) = s.doc.scene.render.size(); h.max(1) as f32 / w.max(1) as f32 };
    let w = p.width.unwrap_or(832);
    let h = p.height.unwrap_or_else(|| ((w as f32 * shape / 16.0) as u32 * 16).max(16));
    if !(64..=4096).contains(&w) || !(64..=4096).contains(&h) { return Err(Error::invalid(format!("pictures of {w}x{h} cannot be made; 64 to 4096 on each side"))) }
    if w % 16 != 0 || h % 16 != 0 { s.note(format!("{w}x{h}: video models want sides that are multiples of 16")) }
    let mut sets: Vec<&str> = vec![];
    for n in p.sets.as_ref().map_or(SETS.map(String::from).to_vec(), |v| v.clone()) {
        sets.push(SETS.iter().find(|x| **x == n).copied().ok_or_else(|| Error::not_found("set", &n, SETS))?);
    }
    let engine = p.engine.as_deref().map(|n| match n.to_uppercase().as_str() { "PATH" => Ok(Engine::Path), "FAST" => Ok(Engine::Fast), "TOON" => Ok(Engine::Toon), "SOLID" => Ok(Engine::Solid), _ => Err(Error::not_found("engine", n, ["PATH", "FAST", "TOON", "SOLID"])) }).transpose()?;
    // the same scene without what is laid over the picture or bends it: all sets have to fit onto each other
    let mut doc = s.doc.clone();
    let scene = doc.scene_mut();
    scene.strips.clear();
    let line = scene.line.mode;
    scene.line.mode = LineMode::On;
    let r = &mut scene.render;
    r.engine = engine.unwrap_or(r.engine);
    r.samples = p.samples.unwrap_or(r.samples).max(1);
    (r.use_motion_blur, r.film_transparent, r.use_animated_seed) = (false, false, false);
    let q = &mut scene.post;
    (q.lens_distortion, q.chromatic_aberration, q.letterbox, q.film_grain) = (0.0, 0.0, 0.0, 0.0);
    let line = if line == LineMode::Auto && scene.render.engine == Engine::Toon { LineMode::On } else { line };

    // ---- key pictures
    let given: Vec<(String, f32)> = match p.keys {
        None if count > 1 => vec![("1".into(), a), ("2".into(), end)],
        None => vec![("1".into(), a)],
        Some(Keys::Frames(v)) => v.iter().enumerate().map(|(i, f)| (format!("{}", i + 1), *f)).collect(),
        Some(Keys::Named(m)) => m.into_iter().collect(),
    };
    let mut keys: Vec<(String, usize)> = vec![];
    for (n, f) in given {
        let k = ((f - a) / step).round();
        if !(k >= 0.0 && k < count as f32) { return Err(Error::invalid(format!("key {n}: frame {f} is not in this shot; its pictures go from frame {a} to {end}"))) }
        if (frames[k as usize] - f).abs() > 1e-3 { s.note(format!("key {n}: there is no picture at frame {f}, the nearest is {}", frames[k as usize])) }
        keys.push((n, k as usize));
    }
    keys.sort_by_key(|k| k.1);
    let kw = p.key_width.unwrap_or(1664.max(w));
    let ks = (kw, ((kw as f32 * h as f32 / w as f32 / 2.0).round() as u32 * 2).max(2));

    // ---- who
    let folk: Vec<String> = doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|x| x.0.clone()).collect();
    let mut chosen: Vec<String> = vec![];
    for n in p.people.iter().flat_map(|n| n.list()) {
        doc.object(n)?;
        if !folk.contains(n) { return Err(Error::invalid(format!("\"{n}\" is no character; objects go into \"things\""))) }
        chosen.push(n.clone());
    }
    let mut groups: Vec<Group> = vec![];
    let whole = |s: &Session, n: &Names| -> Result<HashSet<String>> { Ok(s.targets(Some(n))?.iter().flat_map(|n| s.doc.with_descendants(n)).collect()) };
    let things: Vec<(String, Names)> = match &p.things {
        None => vec![],
        Some(Things::Each(n)) => n.list().iter().map(|n| (n.clone(), Names::One(n.clone()))).collect(),
        Some(Things::Named(m)) => m.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
    };
    for (name, n) in things { groups.push(Group { objects: whole(s, &n)?, name }) }
    let scenery = p.scenery.as_ref().map_or(Ok(HashSet::new()), |n| whole(s, n))?;
    for n in &folk {
        let mut objects: HashSet<String> = doc.with_descendants(n).into_iter().collect();
        objects.extend(doc.objects.iter().filter(|(_, o)| o.modifiers.iter().any(|m| matches!(&m.kind, ModifierKind::Armature { object, .. } if object.as_ref() == Some(n)))).map(|x| x.0.clone()));
        groups.push(Group { name: n.clone(), objects });
    }

    // ---- first look: who is seen, what moves, how far everything is
    let mut seen = vec![0usize; groups.len()];
    let (mut moving, mut last): (IndexSet<String>, HashMap<(Arc<str>, usize), (Affine3A, Arc<RenderMesh>)>) = Default::default();
    let (mut near, mut behind) = (vec![], vec![]);
    // how near the people are in the picture where they are farthest away, 1/metres
    let mut least = f32::INFINITY;
    let small = (208, (208 * h as usize / w as usize).max(8));
    // half a million values tell enough
    let some_of = (small.0 * small.1 * count).div_ceil(500_000);
    let mut cams: Vec<EvalCamera> = vec![];
    let mut lit = HashSet::new();
    for (k, f) in frames.iter().enumerate() {
        s.progress(0.2 * k as f32 / count as f32, "looking at the shot")?;
        let e = s.picture_render(&doc, *f, *f);
        let cam = e.camera.clone().ok_or_else(|| Error::invalid(format!("no camera at frame {f}")))?;
        let mut nth: HashMap<Arc<str>, usize> = HashMap::new();
        for i in e.instances.iter().filter(|i| i.visibility.0 & Visibility::CAMERA != 0) {
            let n = nth.entry(i.object.clone()).or_default();
            *n += 1;
            let was = last.insert((i.object.clone(), *n), (i.transform, i.mesh.clone()));
            if moving.contains(&*i.object) || scenery.contains(&*i.object) { continue }
            let same = |a: &Affine3A, b: &Affine3A| { let far = i.mesh.bounds.size().max_element().max(0.1); a.translation.distance(b.translation) < 5e-4 && a.matrix3.abs_diff_eq(b.matrix3, 5e-4 / far) };
            let moved = match was {
                None => k > 0,
                Some((t, m)) => !same(&t, &i.transform) || (!Arc::ptr_eq(&m, &i.mesh) && (m.positions.len() != i.mesh.positions.len() || m.positions.iter().zip(i.mesh.positions.iter()).any(|(a, b)| a.distance(*b) > 5e-4))),
            };
            if moved { moving.insert(i.object.to_string()); }
        }
        let c = Canvas::new(&e, &cam, small.0, small.1, 1, &owners(&groups), None);
        let mut folks: Vec<f32> = c.depth.iter().zip(&c.who).filter(|x| *x.1 > 0).map(|x| *x.0).collect();
        if folks.len() > 50 { let i = folks.len() / 2; least = least.min(*folks.select_nth_unstable_by(i, f32::total_cmp).1) }
        for (n, (d, who)) in c.depth.iter().zip(&c.who).enumerate() {
            if *who > 0 { seen[*who as usize - 1] += 1 }
            if (n + k) % some_of == 0 { if *who > 0 { near.push(*d) } else { behind.push(*d) } }
        }
        if let Some(l) = key_light(&e) { lit.insert(l.object.clone()); }
        cams.push(cam);
    }
    drop(last);
    if let Some(n) = chosen.iter().find(|n| groups.iter().position(|g| g.name == **n).is_none_or(|i| seen[i] == 0)) { s.note(format!("{n} is not in the picture in this shot")) }
    let mut keep = seen.iter().zip(&groups).map(|(n, g)| if folk.contains(&g.name) { *n > 0 && (chosen.is_empty() || chosen.contains(&g.name)) } else { true }).collect::<Vec<_>>().into_iter();
    groups.retain(|_| keep.next().unwrap());
    let people: Vec<String> = groups.iter().filter(|g| folk.contains(&g.name)).map(|g| g.name.clone()).collect();
    // what is given by name comes last in the folders, people first
    groups.sort_by_key(|g| !people.contains(&g.name));
    let others: Vec<String> = moving.into_iter().filter(|n| !groups.iter().any(|g| g.objects.contains(n))).collect();
    if !others.is_empty() {
        s.note(format!("{} {} too: in mask_moving. `things` gives a mask of its own; what belongs to the place (water, a flag) goes into `scenery`", some(&others), if others.len() == 1 { "moves" } else { "move" }));
        groups.push(Group { name: "moving".into(), objects: others.into_iter().collect() });
    }
    if groups.len() > 100 { return Err(Error::invalid("more than 100 people and things; put things together: {\"Chain\": [\"Link *\"]}")) }
    // metres of the point that this part of the values is nearer than
    let part = |v: &mut Vec<f32>, x: f32| { if v.is_empty() { return None } let i = ((v.len() - 1) as f32 * x) as usize; Some(1.0 / *v.select_nth_unstable_by(i, |a, b| b.total_cmp(a)).1).filter(|d| d.is_finite()) };
    let share = near.len() as f32 / (near.len() + behind.len()).max(1) as f32;
    // the nearest of the people; when they are far away, the ground in front of them should not be all white
    let white = p.near.or_else(|| part(&mut near, 0.002).into_iter().chain(part(&mut behind, 0.1)).reduce(f32::min)).unwrap_or(1.0).max(1e-3);
    let mut black = p.far.unwrap_or(f32::INFINITY);
    // close to them the greys are needed for the people: a hand in front of a hand
    if p.far.is_none() && share > 0.3 && let Some(x) = part(&mut near, 0.98) {
        let used = 1.0 / white - 1.0 / x;
        if used > 0.0 && used < 0.5 / white { black = 1.0 / (1.0 / white - used.max(0.1 / white) / 0.7) }
    }
    if black <= white { return Err(Error::invalid(format!("far ({black} m) must be more than near ({white} m)"))) }
    // a hand at the lens would leave nothing but black for the pictures where she is still far away
    let far_off = ((least - 1.0 / black) / (1.0 / white - 1.0 / black)).clamp(1e-3, 0.99);
    let curve = if far_off.powf(0.75) >= 0.4 { 0.75 } else { (0.4f32.ln() / far_off.ln()).max(0.4) };
    behind.retain(|d| *d > 0.0);
    let back = part(&mut behind, 0.5).unwrap_or(10.0);

    // ---- where to
    let name = p.shot.clone().unwrap_or_else(|| doc.path.as_ref().and_then(|p| p.file_stem()).map_or("scene".into(), |s| s.to_string_lossy().into_owned()));
    let dir = s.doc.resolve_path(p.path.as_deref().unwrap_or(&format!("//guides/{}", safe(&name))));
    let dir = std::path::absolute(&dir).unwrap_or(dir);
    let several = |kind: &str| -> Vec<PathBuf> { groups.iter().map(|g| dir.join(if groups.len() > 1 { format!("{kind}_{}", safe(&g.name)) } else { kind.into() })).collect() };
    let (masks, shadows) = (several("mask"), several("shadow"));
    let on = |n: &str| sets.contains(&n);
    let mut folders: Vec<PathBuf> = ["plain", "place", "depth", "lines", "figure_depth", "figure_lines", "pose"].iter().filter(|n| on(n)).map(|n| dir.join(n)).collect();
    if on("mask") { folders.extend(masks.clone()) }
    if on("shadow") { folders.extend(shadows.clone()) }
    std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
    for f in &folders {
        std::fs::create_dir_all(f).map_err(|e| Error::io(f, e))?;
        // pictures of a longer shot from last time
        for k in count.. { if std::fs::remove_file(f.join(format!("{:04}.png", k + 1))).is_err() { break } }
    }

    // ---- the pictures
    let figures: Vec<Figure> = people.iter().map(|n| Figure::new(&s.doc, n)).collect::<Result<_>>()?;
    let poses: Vec<Vec<Stance>> = figures.iter().map(|f| stances(&s.doc, f, &frames, None)).collect::<Result<_>>()?;
    // the skeleton is the drawn one, which may be held; feet are judged by how they really go
    let held: Vec<f32> = frames.iter().map(|f| genga_eval::drawing(&doc.scene, *f)).collect();
    let drawn: Vec<Vec<Stance>> = if held == frames { poses.clone() } else { figures.iter().map(|f| stances(&s.doc, f, &held, None)).collect::<Result<_>>()? };
    let draws = on("plain") || on("place") || on("lines") || on("figure_lines") || !keys.is_empty();
    if draws { s.renderer()?; }
    let mut lent = if draws { s.take_renderer() } else { None };
    let mut job = Job { s: &mut *s, doc: &doc, frames: &frames, size: (w, h), key_size: ks, line, groups: &groups, sets: &sets, dir: &dir, masks: &masks, shadows: &shadows, grey: [white, black], curve, keys: &keys, figures: &figures, poses: &drawn, held: &held, folders: &folders, shade: vec![false; groups.len()], joints: vec![], warned: IndexSet::new() };
    let done = job.run(&mut lent);
    let (shade, joints, warned) = (job.shade, job.joints, job.warned);
    if let Some(r) = lent { s.give_renderer(r) }
    done?;
    for n in warned { s.note(n) }

    // ---- what a viewer would see
    let (slides, camera) = camera_words(&cams, back, h as f32 / w as f32, fps);
    if let Some(n) = &camera.1 { s.note(n.clone()) }
    let feet = feet_words(s, &figures, &poses, &cams, (w, h));
    if let Some(n) = &feet.1 { s.note(n.clone()) }

    // ---- what the numbers mean
    let write = |n: &str, v: Value| { let f = dir.join(n); std::fs::write(&f, serde_json::to_string(&v).unwrap()).map_err(|e| Error::io(&f, e)) };
    let v3 = |v: Vec3A| { let v = Vec3::from(v).normalize_or_zero(); json!([v.x, v.y, v.z]) };
    write("camera.json", cams.iter().enumerate().map(|(k, c)| {
        let (t, x) = (c.transform, c.camera.half_extent(w, h));
        let mut v = json!({ "picture": k + 1, "frame": frames[k], "seconds": k as f32 / fps, "position": Vec3::from(t.translation).to_array(), "direction": v3(-t.matrix3.z_axis), "up": v3(t.matrix3.y_axis), "right": v3(t.matrix3.x_axis), "lens_mm": c.camera.lens, "sensor_width_mm": c.camera.sensor_width, "half_width_over_distance": x.x, "half_height_over_distance": x.y });
        if let Some(d) = slides.get(k) { v["slide_to_next"] = json!([num(d.x), num(d.y)]) }
        v
    }).collect())?;
    if on("pose") { write("joints.json", json!(joints))? }
    // a folder without a single white pixel tells nothing
    let mut dark = vec![];
    if on("shadow") {
        for (i, g) in groups.iter().enumerate().filter(|(i, _)| !shade[*i]) {
            for k in 0..count { std::fs::remove_file(file(&shadows[i], k)).ok(); }
            std::fs::remove_dir(&shadows[i]).ok();
            dark.push(g.name.clone());
        }
    }
    let left: Vec<String> = folders.iter().filter(|f| f.is_dir()).map(|f| f.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
    let picture = |f: f32| (((f - a) / step).round().max(0.0) as usize).min(count - 1) + 1;
    let parts: Vec<Value> = plan::told(&s.doc, a, end).into_iter().map(|(what, x, y)| json!({ "what": what, "pictures": [picture(x), picture(y)] })).collect();
    let told: Vec<Value> = keys.iter().map(|(n, k)| json!({ "name": n, "picture": k + 1, "frame": frames[*k], "seconds": num(*k as f32 / fps), "file": format!("keys/{}.png", safe(n)) })).collect();
    let every = doc.scene.figures_every;
    let mut n = 0;
    let drawings: Vec<usize> = held.iter().enumerate().map(|(k, f)| { n += (k == 0 || *f != held[k - 1]) as usize; n }).collect();
    let shadow = if shade.iter().any(|x| *x) { "white = the shadow of the person or thing on the place" } else if lit.is_empty() { "none: no light throws shadows" } else { "none: no shadow falls on the place in this shot" };
    write("frames.json", json!({
        "fps": fps, "size": [w, h], "pictures": count, "first": "0001.png", "shot": name, "frames": [a, end], "keys": told, "parts": parts,
        "depth": { "white": format!("{white:.3} m from the camera and nearer"), "black": if black.is_finite() { format!("{black:.3} m and farther") } else { "endlessly far (sky)".into() }, "curve": format!("((1/metres - 1/black) / (1/white - 1/black)) ^ {curve:.2}, the same for all pictures") },
        "folders": {
            "plain": "the drawn picture, without subtitles and lens effects", "place": "the same without people and moving things and without their shadows", "depth": "grey, near = white, soft edges, no lines", "lines": "white ink on black; eyes, brows and mouth too; lines inside of hair at a fifth, except the big locks", "figure_depth": "depth, black where the place is", "figure_lines": "lines of what has a mask, nothing of the place",
            "pose": "OpenPose 18 points and hands; parts of the face that are hidden are left out", "mask": "white = as far as you see it, soft edge of one pixel, ink outside of the body not counted; all masks together are everything that moves", "shadow": shadow, "keys": format!("{}x{}", ks.0, ks.1)
        },
        "people": people, "camera": camera.0, "feet": feet.0,
        "drawings": if every > 1 { json!({ "of_picture": drawings, "meaning": format!("which drawing of the figures each picture shows: they are drawn anew at every {every} frames and held in between; camera and place move in every picture") }) } else { json!("a new one in every picture") }
    }))?;
    let mut out = json!({ "path": dir, "pictures": count, "fps": fps, "size": [w, h], "frames": [a, end], "folders": left, "keys": told, "camera": camera.0, "feet": feet.0, "depth": { "near": num(white), "far": if black.is_finite() { num(black) } else { json!(null) } } });
    if every > 1 { out["drawings"] = json!(n) }
    if !dark.is_empty() { out["no_shadow"] = json!(dark) }
    if b - end >= step { out["left_out"] = json!(format!("the last {:.2} s, so that there are 4n+1 pictures", (b - end) / s.doc.scene.fps)) }
    Ok(out)
}
/// A name as a file.
fn safe(n: &str) -> String {
    n.chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '_' } else { c }).collect()
}
fn file(dir: &Path, k: usize) -> PathBuf {
    dir.join(format!("{:04}.png", k + 1))
}
fn some(v: &[String]) -> String {
    let n = v.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > 4 { format!("{n} and {} more", v.len() - 4) } else { n }
}
/// Object -> number of its group, from 1. The first group that has it counts.
fn owners(groups: &[Group]) -> HashMap<&str, u8> {
    let mut m = HashMap::new();
    for (i, g) in groups.iter().enumerate() { for o in &g.objects { m.entry(&**o).or_insert(i as u8 + 1); } }
    m
}

// ------------------------------------------------------------------------------ the pictures

struct Job<'a> {
    s: &'a mut Session,
    doc: &'a Doc,
    frames: &'a [f32],
    size: (u32, u32),
    key_size: (u32, u32),
    /// how the scene itself wants its lines
    line: LineMode,
    groups: &'a [Group],
    sets: &'a [&'a str],
    dir: &'a Path,
    masks: &'a [PathBuf],
    shadows: &'a [PathBuf],
    grey: [f32; 2],
    curve: f32,
    keys: &'a [(String, usize)],
    figures: &'a [Figure],
    poses: &'a [Vec<Stance>],
    /// the frame whose drawing each picture shows
    held: &'a [f32],
    folders: &'a [PathBuf],
    /// who throws a shadow at all
    shade: Vec<bool>,
    joints: Vec<Value>,
    warned: IndexSet<String>,
}
impl Job<'_> {
    fn run(&mut self, r: &mut Option<Renderer>) -> Result<()> {
        let on = |n: &str| self.sets.contains(&n);
        let (w, h) = self.size;
        let owner = owners(self.groups);
        let total = self.frames.len() as f32;
        let mut before: Option<Arc<EvalScene>> = None;
        let mut empty: Option<EvalScene> = None;
        for (k, f) in self.frames.iter().enumerate() {
            self.s.progress(0.2 + 0.8 * k as f32 / total, &format!("picture {} of {}", k + 1, self.frames.len()))?;
            let e = self.s.picture_render(self.doc, *f, *f);
            for (n, _) in self.keys.iter().filter(|x| x.1 == k) {
                let Some(r) = r.as_mut() else { continue };
                let d = self.dir.join("keys");
                std::fs::create_dir_all(&d).map_err(|e| Error::io(&d, e))?;
                save_picture(&draw(r, &e, self.key_size, self.line, false)?.0, &d.join(format!("{}.png", safe(n))))?;
            }
            // drawn on twos, or a held moment: the same picture again
            if let Some(b) = &before && looks_same(b, &e) {
                for d in self.folders { std::fs::copy(file(d, k - 1), file(d, k)).map_err(|x| Error::io(d, x))?; }
                if let Some(mut j) = self.joints.last().cloned() { (j["picture"], j["frame"]) = (json!(k + 1), json!(f)); self.joints.push(j) }
                before = Some(e);
                continue;
            }
            let ink = on("lines") || on("figure_lines");
            let shapes = ink || ["depth", "figure_depth", "mask", "shadow", "pose"].iter().any(|n| on(n));
            let cam = e.camera.as_ref().ok_or_else(|| Error::invalid("the camera is gone"))?;
            let canvas = shapes.then(|| Canvas::new(&e, cam, w as usize, h as usize, FINE, &owner, key_light(&e)));
            if on("plain") || ink {
                let r = r.as_mut().ok_or_else(|| Error::other("the renderer is gone"))?;
                let (p, l) = draw(r, &e, self.size, self.line, ink)?;
                self.warned.extend(r.warnings());
                if on("plain") { save_picture(&p, &file(&self.dir.join("plain"), k))? }
                if let (Some(l), Some(c)) = (l, &canvas) {
                    let faces = self.faces(k, &e, cam);
                    let l = l.drawn(c, &faces, w as usize);
                    if on("lines") { save_picture(&grey(w, h, |x| l[x]), &file(&self.dir.join("lines"), k))? }
                    // an outline lies half outside
                    if on("figure_lines") { let near = c.near(2); save_picture(&grey(w, h, |x| if near[x] { l[x] } else { 0 }), &file(&self.dir.join("figure_lines"), k))? }
                }
            }
            if on("place") {
                let mut x = EvalScene::clone(&e);
                x.instances.retain(|i| !owner.contains_key(&*i.object));
                let to = file(&self.dir.join("place"), k);
                if let Some(b) = &empty && looks_same(b, &x) {
                    let from = file(&self.dir.join("place"), k - 1);
                    std::fs::copy(&from, &to).map_err(|x| Error::io(&to, x))?;
                } else {
                    let r = r.as_mut().ok_or_else(|| Error::other("the renderer is gone"))?;
                    save_picture(&draw(r, &x, self.size, self.line, false)?.0, &to)?;
                }
                empty = Some(x);
            }
            if let Some(c) = &canvas { self.shapes(k, &e, &owner, c)? }
            before = Some(e);
        }
        Ok(())
    }
    /// The sets that come from the shapes alone.
    fn shapes(&mut self, k: usize, e: &EvalScene, owner: &HashMap<&str, u8>, c: &Canvas) -> Result<()> {
        let on = |n: &str| self.sets.contains(&n);
        let (w, h) = self.size;
        let cam = e.camera.as_ref().ok_or_else(|| Error::invalid("the camera is gone"))?;
        let light = key_light(e);
        if on("mask") {
            for (i, d) in self.masks.iter().enumerate() {
                let id = i as u8 + 1;
                save_picture(&c.mean(|x| (c.who[x] == id) as u8 as f32), &file(d, k))?;
            }
        }
        if on("depth") {
            let [white, black] = self.grey.map(|m| 1.0 / m);
            save_picture(&c.grey(false, |v| ((v - black) / (white - black)).clamp(0.0, 1.0).powf(self.curve)), &file(&self.dir.join("depth"), k))?;
        }
        if on("figure_depth") {
            let [white, black] = self.grey.map(|m| 1.0 / m);
            save_picture(&c.grey(true, |v| ((v - black) / (white - black)).clamp(0.0, 1.0).powf(self.curve)), &file(&self.dir.join("figure_depth"), k))?;
        }
        if on("shadow") {
            for i in 0..self.groups.len() {
                let p = light.and_then(|l| c.shadow(e, cam, l, i as u8 + 1, owner));
                self.shade[i] |= p.is_some();
                save_picture(&p.unwrap_or_else(|| grey(w, h, |_| 0)), &file(&self.shadows[i], k))?;
            }
        }
        if on("pose") {
            let moved = self.moved(k, e);
            let (p, j) = skeleton(self.figures, self.poses, &moved, k, cam, c, (w, h));
            save_picture(&p, &file(&self.dir.join("pose"), k))?;
            self.joints.push(json!({ "picture": k + 1, "frame": self.frames[k], "people": j }));
        }
        Ok(())
    }
}
impl Job<'_> {
    /// A held figure can go along with the camera: from where it was drawn to where it is.
    fn moved(&mut self, k: usize, e: &EvalScene) -> Vec<Affine3A> {
        let at = self.s.eval_render(self.doc, self.held[k]);
        self.figures.iter().map(|f| match (e.objects.get(&*f.name), at.objects.get(&*f.name)) { (Some(a), Some(b)) => a.matrix_world * b.matrix_world.inverse(), _ => Affine3A::IDENTITY }).collect()
    }
    /// Where the eyes and the mouth of everybody are.
    fn faces(&mut self, k: usize, e: &EvalScene, cam: &EvalCamera) -> Vec<Face> {
        let (w, h) = self.size;
        let moved = self.moved(k, e);
        self.figures.iter().zip(self.poses).zip(moved).filter_map(|((f, st), way)| {
            let j = f.joints(&st[k]);
            let m = way * st[k].place(f.scale);
            let at = |n: &str| f.mark(&j, n).map(|p| m.transform_point3(p));
            let see = |p: Vec3| { let v = cam.project(p, w, h); vec3(v.x * w as f32, (1.0 - v.y) * h as f32, v.z) };
            let (l, r, mouth) = (at("eyeL")?, at("eyeR")?, at("mouth")?);
            let mid = (l + r) / 2.0;
            // pixels between the eyes of a face that looks here
            let side = Vec3::from(cam.transform.matrix3.x_axis).normalize() * l.distance(r) / 2.0;
            let far = (see(mid + side) - see(mid - side)).truncate().length();
            let spots = [see(l), see(r), see(mouth)];
            let up = (see(mid) - spots[2]).truncate().normalize_or(Vec2::NEG_Y);
            let id = self.groups.iter().position(|g| g.name == f.name)? as u8 + 1;
            (spots.iter().all(|p| p.z > 0.05) && far >= 9.0).then(|| Face { id, spots: spots.map(|p| p.truncate()), up, far })
        }).collect()
    }
}
/// A face in the picture: eyes and mouth, which way is up, and how many pixels lie between the eyes.
struct Face { id: u8, spots: [Vec2; 3], up: Vec2, far: f32 }

/// What the line set is made of.
struct Ink {
    lines: Vec<u8>,
    /// only the strongest lines, far apart: the big locks of hair
    few: Vec<u8>,
    /// colours without light, as the eye sees steps
    flat: Vec<Vec3>,
}
impl Ink {
    fn drawn(mut self, c: &Canvas, faces: &[Face], w: usize) -> Vec<u8> {
        // combed strands become shine in the hands of a model; painted hair is a flat shape with few lines
        let r = (w as f32 / 330.0).round().max(1.0) as usize;
        let hair = c.inner_hair(r);
        for ((l, few), hair) in self.lines.iter_mut().zip(&self.few).zip(&hair) { if *hair { *l = (*l / 5).max(*few) } }
        for f in faces { self.face(c, f, w) }
        self.lines
    }
    /// Eyes, brows and mouth are painted, not built: their lines come from their colours.
    fn face(&mut self, c: &Canvas, f: &Face, w: usize) {
        let h = self.lines.len() / w;
        let e = f.far;
        let zones = [(f.spots[0] + f.up * 0.12 * e, 0.62 * e), (f.spots[1] + f.up * 0.12 * e, 0.62 * e), (f.spots[2], 0.5 * e)];
        let r = ((0.075 * e).round() as i32).clamp(1, 24);
        let pad = 2.0 * r as f32 + 3.0;
        let lo = zones.iter().map(|z| z.0 - z.1).reduce(Vec2::min).unwrap() - pad;
        let hi = zones.iter().map(|z| z.0 + z.1).reduce(Vec2::max).unwrap() + pad;
        let (x0, y0) = (lo.x.clamp(0.0, w as f32) as usize, lo.y.clamp(0.0, h as f32) as usize);
        let (x1, y1) = (hi.x.clamp(0.0, w as f32) as usize, hi.y.clamp(0.0, h as f32) as usize);
        if x1 < x0 + 4 || y1 < y0 + 4 { return }
        let (bw, bh) = (x1 - x0, y1 - y0);
        let at = |x: usize, y: usize| (y + y0) * w + x + x0;
        // the skin of this face and what is painted on it; hair in front has its own lines
        let own: Vec<bool> = (0..bw * bh).map(|i| c.is(at(i % bw, i / bw), f.id)).collect();
        let flat: Vec<Vec3> = (0..bw * bh).map(|i| self.flat[at(i % bw, i / bw)]).collect();
        let lum: Vec<f32> = flat.iter().zip(&own).map(|(v, o)| if *o { v.dot(vec3(0.3, 0.55, 0.15)) } else { 0.0 }).collect();
        // dark strokes on something lighter: lashes, brows, the line of the mouth, the pupil
        let disc: Vec<[i32; 2]> = (-r..=r).flat_map(|y| (-r..=r).map(move |x| [x, y])).filter(|[x, y]| x * x + y * y <= r * r + 1).collect();
        let spread = |v: &[f32], sign: f32| -> Vec<f32> {
            (0..bw * bh).into_par_iter().map(|i| {
                let (x, y) = ((i % bw) as i32, (i / bw) as i32);
                disc.iter().filter(|d| (0..bw as i32).contains(&(x + d[0])) && (0..bh as i32).contains(&(y + d[1]))).map(|d| v[((y + d[1]) * bw as i32 + x + d[0]) as usize] * sign).fold(f32::MIN, f32::max) * sign
            }).collect()
        };
        let filled = spread(&spread(&lum, 1.0), -1.0);
        let hair = |i: usize| { let (x, y) = (i % bw, i / bw); (y.saturating_sub(1)..=(y + 1).min(bh - 1)).any(|y| (x.saturating_sub(1)..=(x + 1).min(bw - 1)).any(|x| c.is_hair(at(x, y)))) };
        let stroke: Vec<f32> = filled.iter().zip(&lum).enumerate().map(|(i, (a, b))| if hair(i) { 0.0 } else { ((a - b - 0.10) / 0.22).clamp(0.0, 1.0) }).collect();
        // steps of colour, one pixel wide: the iris, its lights, the inside of the mouth
        let slope: Vec<(f32, Vec2)> = (0..bw * bh).into_par_iter().map(|i| {
            let (x, y) = (i % bw, i / bw);
            if x == 0 || y == 0 || x + 1 == bw || y + 1 == bh || !own[i] { return (0.0, Vec2::ZERO) }
            if ![i - 1, i + 1, i - bw, i + bw].iter().all(|k| own[*k]) { return (0.0, Vec2::ZERO) }
            let (u, v) = (flat[i + 1] - flat[i - 1], flat[i + bw] - flat[i - bw]);
            let n = [0, 1, 2].into_iter().max_by(|a, b| (u[*a].powi(2) + v[*a].powi(2)).total_cmp(&(u[*b].powi(2) + v[*b].powi(2)))).unwrap();
            let d = vec2(u[n], v[n]);
            (d.length(), d)
        }).collect();
        for i in 0..bw * bh {
            let (x, y) = (i % bw, i / bw);
            if !own[i] || x < 2 || y < 2 || x + 2 >= bw || y + 2 >= bh { continue }
            let p = vec2((x + x0) as f32 + 0.5, (y + y0) as f32 + 0.5);
            let zone = zones.iter().map(|(c, r)| ((r - p.distance(*c)) / (0.12 * e) + 0.5).clamp(0.0, 1.0)).fold(0.0, f32::max);
            if zone == 0.0 { continue }
            let (g, d) = slope[i];
            let mut line = 0.0;
            if g > 0.12 {
                let d = d.normalize();
                let k = (d.x.round() as i32 + d.y.round() as i32 * bw as i32) as isize;
                let (a, b) = (slope[(i as isize + k) as usize].0, slope[(i as isize - k) as usize].0);
                let beside = [i - 1, i + 1, i - bw, i + bw].iter().any(|k| stroke[*k] > 0.3);
                if g >= a && g > b && !beside { line = ((g - 0.12) / 0.25).clamp(0.0, 1.0) }
            }
            let v = (stroke[i].max(line) * zone * 255.0) as u8;
            let to = &mut self.lines[at(x, y)];
            *to = (*to).max(v);
        }
    }
}
/// The finished picture, and the ink alone.
fn draw(r: &mut Renderer, e: &EvalScene, (w, h): (u32, u32), line: LineMode, ink: bool) -> Result<(RgbaImage, Option<Ink>)> {
    r.sync(e)?;
    let f = r.render(&View { width: w, height: h, ..View::of(e)? }, &e.scene.render, &mut |_| true)?;
    let l = ink.then(|| {
        let room = w as f32 / 208.0;
        let lines = |n: usize, room: f32| post::lines(&f, &e.scene, e.frame, Some((n, room)));
        Ink { lines: lines(2, room), few: lines(1, 5.0 * room), flat: f.albedo.iter().map(|c| Vec3::from(*c).max(Vec3::ZERO).powf(0.5).min(Vec3::ONE)).collect() }
    });
    let mut scene = Scene::clone(&e.scene);
    scene.line.mode = line;
    Ok((post::finish(f, &scene, e.frame), l))
}
fn grey(w: u32, h: u32, f: impl Fn(usize) -> u8) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| { let v = f((y * w + x) as usize); image::Rgba([v, v, v, 255]) })
}
/// The light whose shadows are seen: the strongest sun, else the strongest lamp.
fn key_light(e: &EvalScene) -> Option<&EvalLight> {
    let sun = |l: &EvalLight| l.light.kind == LightKind::Sun;
    e.lights.iter().filter(|l| l.light.use_shadow && l.light.energy > 0.0).max_by(|a, b| sun(a).cmp(&sun(b)).then(a.light.energy.total_cmp(&b.light.energy)))
}
/// From a point to the light, as long as the way is.
fn to_light(l: &EvalLight, p: Vec3) -> Vec3 {
    if l.light.kind == LightKind::Sun { Vec3::from(l.transform.matrix3.z_axis).normalize_or_zero() * 1e4 } else { Vec3::from(l.transform.translation) - p }
}

/// What lies in front, for every sample of a picture.
struct Canvas {
    w: usize,
    h: usize,
    fine: usize,
    /// 1 / metres, 0 = nothing there
    depth: Vec<f32>,
    /// number of the group, 0 = the place
    who: Vec<u8>,
    /// turned to the light, and shows shadows
    lit: Vec<bool>,
    hair: Vec<bool>,
}
/// Three corners on the screen with 1 / metres (without perspective: metres), and what it is.
struct Piece { p: [Vec3; 3], who: u8, lit: bool, hair: bool }
impl Canvas {
    fn new(e: &EvalScene, cam: &EvalCamera, w: usize, h: usize, fine: usize, owner: &HashMap<&str, u8>, light: Option<&EvalLight>) -> Canvas {
        let (ww, hh) = (w * fine, h * fine);
        let (view, proj) = (cam.view(), cam.projection(w as u32, h as u32));
        let ortho = cam.camera.kind == CameraKind::Ortho;
        let eye = cam.position();
        let pieces: Vec<Piece> = e.instances.par_iter().filter(|i| i.visibility.0 & Visibility::CAMERA != 0).flat_map_iter(|i| {
            let who = owner.get(&*i.object).copied().unwrap_or(0);
            let at: Vec<Vec3> = i.mesh.positions.iter().map(|p| i.transform.transform_point3(*p)).collect();
            // cartoon materials can be told to show no shadows
            let shows: Vec<bool> = i.materials.iter().map(|m| m.as_ref().and_then(|m| e.materials.get(m)).is_none_or(|m| !m.node_tree.nodes.values().any(|n| n.inputs.get("Shadow Strength").is_some_and(|v| v.as_f32() <= 0.0)))).collect();
            let strands: Vec<bool> = i.materials.iter().map(|m| who > 0 && m.as_ref().is_some_and(|m| m.to_lowercase().contains("hair"))).collect();
            let mut out = vec![];
            for (n, t) in i.mesh.indices.iter().enumerate() {
                let hair = i.mesh.tri_material.get(n).map_or(strands.first(), |m| strands.get(*m as usize)).copied().unwrap_or(false);
                let q = t.map(|i| at[i as usize]);
                let lit = who == 0 && light.is_some_and(|l| {
                    let n = (q[1] - q[0]).cross(q[2] - q[0]);
                    let see = if ortho { -Vec3::from(cam.transform.matrix3.z_axis) } else { q[0] - eye };
                    n.dot(to_light(l, q[0])) * n.dot(see) < 0.0
                }) && i.mesh.tri_material.get(n).and_then(|m| shows.get(*m as usize)).copied().unwrap_or(true);
                let q = q.map(|p| view.transform_point3(p));
                let mut c: Vec<Vec3> = vec![];
                for i in 0..3 {
                    let (a, b) = (q[i], q[(i + 1) % 3]);
                    const Z: f32 = -0.02;
                    if a.z < Z { c.push(a) }
                    if (a.z < Z) != (b.z < Z) { c.push(a.lerp(b, (Z - a.z) / (b.z - a.z))) }
                }
                let c: Vec<Vec3> = c.iter().map(|v| { let c = proj * v.extend(1.0); vec3((c.x / c.w * 0.5 + 0.5) * ww as f32, (0.5 - c.y / c.w * 0.5) * hh as f32, if ortho { -v.z } else { -1.0 / v.z }) }).collect();
                for k in 2..c.len() {
                    let p = [c[0], c[k - 1], c[k]];
                    let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
                    if hi.x > 0.0 && hi.y > 0.0 && lo.x < ww as f32 && lo.y < hh as f32 { out.push(Piece { p, who, lit, hair }) }
                }
            }
            out
        }).collect();
        const ROWS: usize = 48;
        let (mut depth, mut who, mut lit, mut hair) = (vec![0f32; ww * hh], vec![0u8; ww * hh], vec![false; ww * hh], vec![false; ww * hh]);
        // which pieces touch which band of rows
        let mut bands: Vec<Vec<u32>> = vec![vec![]; hh.div_ceil(ROWS)];
        for (i, x) in pieces.iter().enumerate() {
            let y = |v: f32| (v.max(0.0) as usize).min(hh - 1) / ROWS;
            let (a, b) = (x.p.iter().map(|p| p.y).fold(f32::MAX, f32::min), x.p.iter().map(|p| p.y).fold(f32::MIN, f32::max));
            for band in &mut bands[y(a)..=y(b)] { band.push(i as u32) }
        }
        depth.par_chunks_mut(ww * ROWS).zip(who.par_chunks_mut(ww * ROWS)).zip(lit.par_chunks_mut(ww * ROWS)).zip(hair.par_chunks_mut(ww * ROWS)).zip(&bands).enumerate().for_each(|(n, ((((d, o), l), a), list))| {
            let from = n * ROWS;
            for x in list.iter().map(|i| &pieces[*i as usize]) {
                fill(ww, from, from + d.len() / ww, x.p, |i, z| {
                    let z = if ortho { 1.0 / z.max(1e-6) } else { z };
                    if z > d[i] { (d[i], o[i], l[i], a[i]) = (z, x.who, x.lit, x.hair) }
                });
            }
        });
        Canvas { w, h, fine, depth, who, lit, hair }
    }
    fn sample(&self, x: usize, y: usize, i: usize) -> usize {
        (y * self.fine + i / self.fine) * self.w * self.fine + x * self.fine + i % self.fine
    }
    /// A picture out of the mean of all samples of a pixel.
    fn mean(&self, f: impl Fn(usize) -> f32 + Sync) -> RgbaImage {
        self.each(|x, y| { let n = self.fine * self.fine; (0..n).map(|i| f(self.sample(x, y, i))).sum::<f32>() / n as f32 })
    }
    /// The same for depths: first the mean, then the grey, so that edges stay soft. `alone`: without the place.
    fn grey(&self, alone: bool, f: impl Fn(f32) -> f32 + Sync) -> RgbaImage {
        self.each(|x, y| { let n = self.fine * self.fine; f((0..n).map(|i| self.sample(x, y, i)).map(|i| if alone && self.who[i] == 0 { 0.0 } else { self.depth[i] }).sum::<f32>() / n as f32) })
    }
    fn middle(&self, i: usize) -> usize {
        self.sample(i % self.w, i / self.w, self.fine * self.fine / 2)
    }
    fn is_hair(&self, i: usize) -> bool { self.hair[self.middle(i)] }
    /// Is it this person, and not their hair?
    fn is(&self, i: usize, id: u8) -> bool {
        let k = self.middle(i);
        self.who[k] == id && !self.hair[k]
    }
    /// Pixels no further than `r` from somebody or something with a mask.
    fn near(&self, r: usize) -> Vec<bool> {
        wider(&(0..self.w * self.h).map(|i| self.who[self.middle(i)] > 0).collect::<Vec<_>>(), self.w, r)
    }
    /// Hair, but not its outline.
    fn inner_hair(&self, r: usize) -> Vec<bool> {
        wider(&(0..self.w * self.h).map(|i| !self.hair[self.middle(i)]).collect::<Vec<_>>(), self.w, r).iter().map(|x| !x).collect()
    }
    fn each(&self, f: impl Fn(usize, usize) -> f32 + Sync) -> RgbaImage {
        let mut out = vec![255u8; self.w * self.h * 4];
        out.par_chunks_mut(self.w * 4).enumerate().for_each(|(y, row)| for (x, p) in row.chunks_exact_mut(4).enumerate() { p[..3].fill((f(x, y) * 255.0).round() as u8) });
        RgbaImage::from_raw(self.w as u32, self.h as u32, out).unwrap()
    }
    /// Where a group keeps the light from the place; `None` = nowhere.
    fn shadow(&self, e: &EvalScene, cam: &EvalCamera, l: &EvalLight, id: u8, owner: &HashMap<&str, u8>) -> Option<RgbaImage> {
        let (mut at, mut faces): (Vec<Vec3>, Vec<[u32; 3]>) = Default::default();
        for i in e.instances.iter().filter(|i| i.visibility.0 & Visibility::SHADOW != 0 && owner.get(&*i.object) == Some(&id)) {
            let n = at.len() as u32;
            at.extend(i.mesh.positions.iter().map(|p| i.transform.transform_point3(*p)));
            faces.extend(i.mesh.indices.iter().map(|t| t.map(|x| x + n)));
        }
        if faces.is_empty() { return None }
        let body = MeshBvh::new(&Mesh::from_polygons(at, &faces, &[]).ok()?);
        let (proj, t, ortho) = (cam.projection(self.w as u32, self.h as u32), cam.transform, cam.camera.kind == CameraKind::Ortho);
        let (ww, hh) = ((self.w * self.fine) as f32, (self.h * self.fine) as f32);
        // 0 = no place that could show it, 1 = light, 2 = dark
        let test = |i: usize| -> u8 {
            if self.who[i] != 0 || !self.lit[i] || self.depth[i] <= 0.0 { return 0 }
            let d = 1.0 / self.depth[i];
            let n = vec2(((i % (self.w * self.fine)) as f32 + 0.5) / ww * 2.0 - 1.0, 1.0 - ((i / (self.w * self.fine)) as f32 + 0.5) / hh * 2.0);
            let v = if ortho { vec2((n.x - proj.w_axis.x) / proj.x_axis.x, (n.y - proj.w_axis.y) / proj.y_axis.y) } else { vec2((n.x + proj.z_axis.x) / proj.x_axis.x, (n.y + proj.z_axis.y) / proj.y_axis.y) * d };
            let p = Vec3::from(t.translation + t.matrix3 * Vec3A::new(v.x, v.y, -d));
            let way = to_light(l, p);
            // a little off the ground: soles stand on it
            let from = p + way.normalize_or_zero() * (2e-3 + 2e-4 * d);
            if body.ray(from, way, 1.0).is_some() { 2 } else { 1 }
        };
        // one sample per pixel first, all of them only where something changes
        let n = self.fine * self.fine;
        let rough: Vec<u8> = (0..self.w * self.h).into_par_iter().map(|i| {
            let (x, y) = (i % self.w, i / self.w);
            let whole = (0..n).all(|k| { let j = self.sample(x, y, k); self.who[j] == 0 && self.lit[j] && self.depth[j] > 0.0 });
            if whole { test(self.sample(x, y, n / 2)) } else { 3 }
        }).collect();
        if rough.iter().all(|x| *x == 1) { return None }
        let p = self.each(|x, y| {
            let c = rough[y * self.w + x];
            let near = (y.saturating_sub(1)..(y + 2).min(self.h)).flat_map(|b| (x.saturating_sub(1)..(x + 2).min(self.w)).map(move |a| (a, b)));
            if c != 3 && near.into_iter().all(|(a, b)| rough[b * self.w + a] == c || rough[b * self.w + a] == 3) { return (c == 2) as u8 as f32 }
            (0..n).filter(|k| test(self.sample(x, y, *k)) == 2).count() as f32 / n as f32
        });
        p.as_raw().par_chunks(4).any(|c| c[0] > 0).then_some(p)
    }
}
/// Everything within a square of `r` pixels around what is set.
fn wider(v: &[bool], w: usize, r: usize) -> Vec<bool> {
    let h = v.len() / w;
    let row: Vec<bool> = (0..v.len()).into_par_iter().map(|i| { let (x, y) = (i % w, i / w); (x.saturating_sub(r)..(x + r + 1).min(w)).any(|x| v[y * w + x]) }).collect();
    (0..v.len()).into_par_iter().map(|i| { let (x, y) = (i % w, i / w); (y.saturating_sub(r)..(y + r + 1).min(h)).any(|y| row[y * w + x]) }).collect()
}
/// All samples of a triangle in rows `from..to`: number counted from row `from`, and the third coordinate there.
fn fill(w: usize, from: usize, to: usize, [a, b, c]: [Vec3; 3], mut put: impl FnMut(usize, f32)) {
    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if area.abs() < 1e-9 { return }
    let lo = |x: f32, y: f32, z: f32, min: usize, max: usize| (x.min(y).min(z) - 0.5).ceil().clamp(min as f32, max as f32) as usize;
    let hi = |x: f32, y: f32, z: f32, min: usize, max: usize| ((x.max(y).max(z) - 0.5).floor() + 1.0).clamp(min as f32, max as f32) as usize;
    let (x0, x1) = (lo(a.x, b.x, c.x, 0, w), hi(a.x, b.x, c.x, 0, w));
    for y in lo(a.y, b.y, c.y, from, to)..hi(a.y, b.y, c.y, from, to) {
        let py = y as f32 + 0.5;
        for x in x0..x1 {
            let px = x as f32 + 0.5;
            let u = ((c.x - b.x) * (py - b.y) - (c.y - b.y) * (px - b.x)) / area;
            let v = ((a.x - c.x) * (py - c.y) - (a.y - c.y) * (px - c.x)) / area;
            let t = 1.0 - u - v;
            if u >= 0.0 && v >= 0.0 && t >= 0.0 { put((y - from) * w + x, u * a.z + v * b.z + t * c.z) }
        }
    }
}

// ------------------------------------------------------------------------------ skeletons

/// OpenPose's way to draw a body and two hands, for everybody; and where the joints are.
fn skeleton(figures: &[Figure], poses: &[Vec<Stance>], moved: &[Affine3A], k: usize, cam: &EvalCamera, c: &Canvas, (w, h): (u32, u32)) -> (RgbaImage, serde_json::Map<String, Value>) {
    const LIMBS: [[usize; 2]; 17] = [[1, 2], [1, 5], [2, 3], [3, 4], [5, 6], [6, 7], [1, 8], [8, 9], [9, 10], [1, 11], [11, 12], [12, 13], [1, 0], [0, 14], [14, 16], [0, 15], [15, 17]];
    const HUES: [[u8; 3]; 18] = [[255, 0, 0], [255, 85, 0], [255, 170, 0], [255, 255, 0], [170, 255, 0], [85, 255, 0], [0, 255, 0], [0, 255, 85], [0, 255, 170], [0, 255, 255], [0, 170, 255], [0, 85, 255], [0, 0, 255], [85, 0, 255], [170, 0, 255], [255, 0, 255], [255, 0, 170], [255, 0, 85]];
    let mut out = RgbaImage::from_pixel(w, h, image::Rgba([0, 0, 0, 255]));
    // as thick as OpenPose draws them, whatever the size
    let thick = (h as f32 / 116.0).max(1.5);
    let mut all = serde_json::Map::new();
    for ((f, st), way) in figures.iter().zip(poses).zip(moved) {
        let st = &st[k];
        let (j, m) = (f.joints(st), *way * st.place(f.scale));
        let see = |p: Vec3| { let v = cam.project(m.transform_point3(p), w, h); vec3(v.x * w as f32, (1.0 - v.y) * h as f32, v.z) };
        // is it on the visible side? hair and hands may cover the face
        let open = |q: Vec3, slack: f32| {
            let (x, y) = ((q.x * c.fine as f32) as i32, (q.y * c.fine as f32) as i32);
            let (ww, hh) = ((c.w * c.fine) as i32, (c.h * c.fine) as i32);
            x >= 0 && y >= 0 && x < ww && y < hh && 1.0 / c.depth[(y * ww + x) as usize].max(1e-6) > q.z - slack
        };
        let b = &f.bones;
        let head = *b.head.last().unwrap_or(&b.hips);
        let mark = |n: &str| f.mark(&j, n).unwrap_or(j[head].at);
        let r = f.size.head * f.scale;
        let neck = (j[b.arm[LEFT][0]].at + j[b.arm[RIGHT][0]].at) / 2.0;
        let body: Vec<Vec3> = [mark("nose"), neck].into_iter().chain(b.arm[RIGHT].iter().chain(&b.arm[LEFT]).chain(&b.leg[RIGHT]).chain(&b.leg[LEFT]).map(|i| j[*i].at)).chain([mark("eyeR"), mark("eyeL"), mark("earR"), mark("earL")]).map(see).collect();
        let shown: Vec<bool> = body.iter().enumerate().map(|(i, q)| q.z > 0.1 && match i { 0 => open(*q, 0.06 * r), 14 | 15 => open(*q, 0.10 * r), 16 | 17 => open(*q, 0.45 * r), _ => true }).collect();
        for (i, l) in LIMBS.iter().enumerate() {
            if shown[l[0]] && shown[l[1]] { blob(&mut out, body[l[0]], body[l[1]], thick, true, HUES[i].map(|c| (c as f32 * 0.6) as u8)) }
        }
        for (i, q) in body.iter().enumerate() { if shown[i] { blob(&mut out, *q, *q, thick, false, HUES[i]) } }
        for side in [RIGHT, LEFT] {
            // wrist, then four places on every finger
            let wrist = see(j[b.arm[side][2]].at);
            if wrist.z < 0.1 { continue }
            for finger in 0..5 {
                let own: Vec<usize> = (0..3).filter_map(|k| b.fingers[side].iter().find(|x| x.1 == finger && x.2 == k).map(|x| x.0)).collect();
                let mut line = vec![wrist];
                line.extend(own.iter().map(|i| see(j[*i].at)));
                if let [.., before, tip] = own[..] {
                    let long = f.armature.bones[tip].length();
                    line.push(see(f.carry(&j, tip, f.rest[tip].at + (f.rest[tip].at - f.rest[before].at).normalize_or_zero() * long)));
                }
                if line.len() < 2 { continue }
                for (n, x) in line.windows(2).enumerate() {
                    blob(&mut out, x[0], x[1], thick * 0.25, false, color::hsv_to_rgb([(finger * 4 + n) as f32 / 20.0, 1.0, 1.0]).map(|c| (c * 255.0) as u8));
                }
                for q in &line { blob(&mut out, *q, *q, (0.012 * h as f32 / q.z).clamp(thick * 0.25, thick * 0.75), false, [0, 0, 255]) }
            }
        }
        let feet: Vec<Value> = [RIGHT, LEFT].iter().map(|x| json!(sole(f, st, *x).map(|p| way.transform_point3(p).to_array()))).collect();
        let world: Vec<[f32; 3]> = [neck, j[b.hips].at, j[head].at].into_iter().chain(b.arm[RIGHT].iter().chain(&b.arm[LEFT]).chain(&b.leg[RIGHT]).chain(&b.leg[LEFT]).map(|i| j[*i].at)).map(|p| m.transform_point3(p).to_array()).collect();
        all.insert(f.name.clone(), json!({ "seen": body.iter().zip(&shown).map(|(q, s)| json!([q.x, q.y, q.z, s])).collect::<Vec<_>>(), "neck_hips_head_arms_legs": world, "heel_ball": feet }));
    }
    (out, all)
}
/// Heel and ball of a foot in the world.
fn sole(f: &Figure, st: &Stance, side: usize) -> [Vec3; 2] {
    let (j, m) = (f.joints(st), st.place(f.scale));
    let a = f.bones.leg[side][2];
    let t = f.turned(&j, a);
    [f.sole[side].heel, f.sole[side].ball].map(|p| m.transform_point3(j[a].at + t * p))
}
/// A round dot, or a limb: a long ellipse between two points (`thin`) or a line.
pub(super) fn blob(p: &mut RgbaImage, a: Vec3, b: Vec3, r: f32, thin: bool, c: [u8; 3]) {
    let (a, b) = (vec2(a.x, a.y), vec2(b.x, b.y));
    if !a.is_finite() || !b.is_finite() || a.abs().max(b.abs()).max_element() > 1e5 { return }
    let (lo, hi) = (a.min(b) - r - 1.0, a.max(b) + r + 1.0);
    let (w, h) = (p.width() as f32, p.height() as f32);
    let (mid, d) = ((a + b) / 2.0, b - a);
    let (half, along) = ((d.length() / 2.0).max(1e-3), d.normalize_or(Vec2::X));
    for y in lo.y.clamp(0.0, h) as u32..hi.y.clamp(0.0, h) as u32 {
        for x in lo.x.clamp(0.0, w) as u32..hi.x.clamp(0.0, w) as u32 {
            let q = vec2(x as f32 + 0.5, y as f32 + 0.5);
            let (u, v) = ((q - mid).dot(along), (q - mid).perp_dot(along));
            let inside = if thin { (u / half).powi(2) + (v / r).powi(2) <= 1.0 } else { let over = (u.abs() - half).max(0.0); over * over + v * v <= r * r };
            if inside { p.put_pixel(x, y, image::Rgba([c[0], c[1], c[2], 255])) }
        }
    }
}

// ------------------------------------------------------------------------------ what a viewer would see

/// "3 to 5, 9" out of numbers.
fn runs(v: &[usize]) -> String {
    let mut out: Vec<[usize; 2]> = vec![];
    for x in v { match out.last_mut() { Some(l) if l[1] + 1 >= *x => l[1] = *x, _ => out.push([*x, *x]) } }
    out.iter().map(|[a, b]| if a == b { a.to_string() } else { format!("{a} to {b}") }).collect::<Vec<_>>().join(", ")
}
/// How far the background slides from picture to picture, in words and pixels; and a warning.
fn camera_words(cams: &[EvalCamera], back: f32, shape: f32, fps: f32) -> (Vec<Vec2>, (String, Option<String>)) {
    const SPOTS: [[f32; 2]; 5] = [[0.0, 0.0], [-0.5, -0.5], [0.5, -0.5], [-0.5, 0.5], [0.5, 0.5]];
    // the same push is a bigger step when the pictures are further apart
    let jerk = (JERK * (16.0 / fps).powi(2)).clamp(0.5, 4.0);
    let (w, h) = (832, (832.0 * shape).round().max(1.0) as u32);
    let moves: Vec<[Vec2; 5]> = cams.windows(2).map(|c| SPOTS.map(|[x, y]| {
        let e = c[0].camera.half_extent(w, h);
        let d = if c[0].camera.kind == CameraKind::Ortho { 1.0 } else { back };
        let p = c[0].transform.transform_point3(vec3(x * e.x * d, y * e.y * d, -back));
        let q = c[1].project(p, w, h);
        vec2((x * 0.5 + 0.5 - q.x) * WIDE, (q.y - y * 0.5 - 0.5) * WIDE * shape) * vec2(1.0, -1.0)
    })).collect();
    let mean: Vec<Vec2> = moves.iter().map(|m| m.iter().sum::<Vec2>() / 5.0).collect();
    let speed: Vec<f32> = moves.iter().map(|m| m.iter().map(|v| v.length()).sum::<f32>() / 5.0).collect();
    let (top, at) = speed.iter().enumerate().fold((0.0, 0), |b, (i, v)| if *v > b.0 { (*v, i + 1) } else { b });
    if top < 0.2 { return (mean, ("the camera stands still".into(), None)) }
    // `change[i]`: between picture i + 2 and its neighbours
    let change: Vec<f32> = moves.windows(2).map(|m| m[0].iter().zip(&m[1]).map(|(a, b)| a.distance(*b)).sum::<f32>() / 5.0).collect();
    let (most, when) = change.iter().enumerate().fold((0.0, 2), |b, (i, v)| if *v > b.0 { (*v, i + 2) } else { b });
    let bad: Vec<usize> = change.iter().enumerate().filter(|x| *x.1 > jerk).map(|x| x.0 + 2).collect();
    let words = format!("the picture slides up to {top:.1} pixels from one to the next (at {at}; counted at 832 wide); that changes by at most {most:.1} (at {when}): {}", if bad.is_empty() { "even" } else { "it jerks" });
    let warning = (!bad.is_empty()).then(|| format!("the camera jerks at picture{} {}: its slide changes by up to {most:.1} pixels from one picture to the next, and more than {jerk:.1} is seen (832 wide, {fps} a second). Use fewer keys with soft tangents, let it start and stop over more frames, let it follow late; leave it if a shake is meant", if bad.len() == 1 { "" } else { "s" }, runs(&bad)));
    (mean, (words, warning))
}
/// Feet that move over the ground while they stand on it, in words; and a warning.
fn feet_words(s: &mut Session, figures: &[Figure], poses: &[Vec<Stance>], cams: &[EvalCamera], (w, h): (u32, u32)) -> (String, Option<String>) {
    let stage = Stage::new(s);
    let (mut bad, mut looked) = (vec![], false);
    for (f, st) in figures.iter().zip(poses) {
        for (side, name) in [(LEFT, "left"), (RIGHT, "right")] {
            let at: Vec<[Vec3; 2]> = st.iter().map(|x| sole(f, x, side)).collect();
            let down: Vec<[bool; 2]> = at.iter().map(|x| x.map(|p| stage.ground(p + Vec3::Z * 0.25 * f.size.leg * f.scale).is_some_and(|g| p.z - g.0 < 0.01 * f.size.leg * f.scale))).collect();
            let seen = |k: usize| at[k].iter().any(|p| { let q = cams[k].project(*p, w, h); q.z > 0.0 && (0.0..1.0).contains(&q.x) && (0.0..1.0).contains(&q.y) });
            looked |= (0..at.len()).any(seen);
            // the part that stands stillest counts: a foot rolls over heel and ball
            let slip: Vec<f32> = (1..at.len()).map(|k| if !seen(k) { 0.0 } else { (0..2).filter(|i| down[k - 1][*i] && down[k][*i]).map(|i| at[k][i].truncate().distance(at[k - 1][i].truncate())).reduce(f32::min).unwrap_or(0.0) }).collect();
            let mut k = 0;
            while k < slip.len() {
                let from = k;
                while k < slip.len() && slip[k] > 0.0015 { k += 1 }
                let way: f32 = slip[from..k].iter().sum();
                if way > 0.02 { bad.push(format!("{}'s {name} foot slides {:.0} cm at pictures {} to {}", f.name, (way * 100.0).max(2.0), from + 1, k + 1)) }
                k += 1;
            }
        }
    }
    if bad.is_empty() { return (if looked { "no foot slides while it stands" } else { "no feet are seen" }.into(), None) }
    let n = bad.len();
    let list = bad.into_iter().take(8).collect::<Vec<_>>().join("; ");
    let list = if n > 8 { format!("{list}; and {} more", n - 8) } else { list };
    (list.clone(), Some(format!("{list}. A foot that stands does not move, unless a skid is meant: act.walk and act.run keep feet in place, and a pose with both feet given holds them")))
}

pub(crate) fn register(r: &mut Registry) {
    r.op("film.guides", guides_op).read_only();
}
