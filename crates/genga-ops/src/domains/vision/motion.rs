//! `motion.from_video`: a person in a film moves a character.

use super::retarget;
use crate::*;
use genga_core::*;
use genga_vision::{motion::{self, CameraMove, Settings}, views, *};
use schemars::JsonSchema;
use serde::Deserialize;
use std::hash::{Hash, Hasher};

#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum Person {
    /// counted from the left, from 1
    Number(usize),
    /// a place on the person in the first picture, 0..1 from the top left corner
    Place([f32; 2]),
}

/// Take the motion of a person out of a film and put it on a character: body, hands, blinking, mouth.
///
/// The person should be at least a quarter of the picture high and wholly visible; a camera that stands still gives the best result. The answer has a picture with the film and the character side by side: check it. Keys go into a new action, one per frame, so everything can be edited. The networks for it were trained on pictures with non-commercial terms, check before you sell. The networks look at a second of film in about ten seconds; a second call with other settings on the same film is quick.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct FromVideo {
    /// MP4, MOV, MKV, WebM, GIF
    video: String,
    /// the armature (or a mesh that follows it); default: the selected one or the only one. Without any armature a plain skeleton is added
    character: Option<String>,
    /// whom to follow: a number from the left, or a place [x, y] in the first picture; default: the largest
    person: Option<Person>,
    /// seconds in the film
    start: Option<f32>,
    /// seconds in the film; default: 20 s after `start` or the end
    end: Option<f32>,
    /// where the motion begins in the scene; default: the scene's first frame
    frame_start: Option<f32>,
    /// "none" (default) or "anime": poses held for two drawings (12 per second) and stronger
    stylize: Option<String>,
    /// stay on the spot instead of travelling
    #[serde(default)]
    in_place: bool,
    /// fingers and wrists (default true)
    hands: Option<bool>,
    /// blinking, mouth and brows, if the character has such expressions (default true)
    face: Option<bool>,
    /// what the camera of the film does: "auto" (default), "fixed", "pan" (turns on its stand) or "travel" (is carried along)
    camera: Option<String>,
    /// focal length of the film's camera in mm on a 36 mm wide picture; default 36. Phones about 26, films 35 to 50
    lens: Option<f32>,
    /// how far the film's camera looks down, degrees; default: found from the feet
    tilt: Option<f32>,
    /// height of the person, metres (default 1.7); only their proportion to the distance matters
    height: Option<f32>,
    /// also add a camera that sees the character as the film saw the person
    #[serde(default)]
    add_camera: bool,
    /// where to save the picture for checking
    picture: Option<String>,
}

/// What the networks saw, kept for the next call with other settings.
fn kept(key: u64) -> std::path::PathBuf {
    std::env::temp_dir().join("genga").join(format!("seen-{key:016x}.json"))
}

pub(super) fn from_video(s: &mut Session, p: FromVideo) -> Result<Value> {
    let path = s.doc.resolve_path(&p.video);
    let strong = match p.stylize.as_deref().unwrap_or("none") {
        "none" => false,
        "anime" => true,
        o => return Err(Error::invalid(format!("`stylize`: \"{o}\" is not known; use \"none\" or \"anime\""))),
    };
    let camera = match p.camera.as_deref().unwrap_or("auto") {
        "auto" => CameraMove::Auto,
        "fixed" => CameraMove::Fixed,
        "pan" => CameraMove::Pan,
        "travel" => CameraMove::Travel,
        o => return Err(Error::invalid(format!("`camera`: \"{o}\" is not known; use \"auto\", \"fixed\", \"pan\" or \"travel\""))),
    };
    for (name, v, a, b) in [("lens", p.lens, 5.0, 1000.0), ("tilt", p.tilt, -80.0, 89.0), ("height", p.height, 0.1, 10.0)] {
        if v.is_some_and(|v| !(a..=b).contains(&v)) {
            return Err(Error::invalid(format!("`{name}` must be between {a} and {b}")));
        }
    }
    let rig = character(s, p.character.as_deref())?;
    let parts = p.hands.unwrap_or(true) || p.face.unwrap_or(true);
    let need = Need { find: true, lift: true, parts };
    models::need(&People::models(need))?;

    let mut film = genga_video::Movie::open(&path)?;
    let info = film.info();
    let from = p.start.unwrap_or(0.0).max(0.0);
    let to = p.end.unwrap_or(from + 20.0).min(info.seconds.max(1.0 / 60.0));
    if to - from < 0.12 {
        return Err(Error::invalid(format!("nothing to read between {from} s and {to} s: the film is {:.2} s long", info.seconds)));
    }
    // a picture for each frame of the scene, or for every second one
    let scene = s.doc.scene.fps as f32;
    let step = (scene / 31.0).ceil().max(1.0);
    let fps = scene / step;
    let count = ((to - from) * fps).round().max(3.0) as usize;
    if count > 1800 {
        return Err(Error::invalid(format!("{count} pictures are too many for one call; read at most {} seconds at a time with `start` and `end`", (1800.0 / fps) as u32)));
    }
    let who = match p.person {
        None => Who::Best,
        Some(Person::Number(n)) => Who::Number(n),
        Some(Person::Place([x, y])) => Who::At(vec2(x, y)),
    };
    let key = {
        let mut h = std::hash::DefaultHasher::new();
        let meta = std::fs::metadata(&path).map_err(|e| Error::io(&path, e))?;
        (&path, meta.len(), meta.modified().ok(), from.to_bits(), count, fps.to_bits(), format!("{who:?}"), parts, 2).hash(&mut h);
        h.finish()
    };
    let old: Option<Clip> = std::fs::read(kept(key)).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let rgb = |i: &image::RgbaImage| image::DynamicImage::ImageRgba8(i.clone()).to_rgb8();
    let clip = match old {
        Some(c) => c,
        None => {
            let people = People::load(need)?;
            let c = watch(count, fps, who, &people, parts, &mut |i| Ok(rgb(&*film.at((from + i as f32 / fps) as f64)?)), &mut |i| s.progress(i as f32 / count as f32 * 0.9, &format!("looking at picture {} of {count}", i + 1)))?;
            let file = kept(key);
            // only saves time: no harm when the disk is full
            let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|_| std::fs::write(&file, serde_json::to_vec(&c).unwrap_or_default()));
            c
        }
    };
    s.progress(0.9, "working out the motion")?;
    let long = clip.size[0].max(clip.size[1]) as f32;
    let m = motion::solve(&clip, &Settings { focal: p.lens.map(|l| l / 36.0 * long), tilt: p.tilt.map(f32::to_radians), height: p.height.unwrap_or(1.7), camera })?;
    m.warnings.iter().for_each(|w| s.note(w.clone()));
    let start = p.frame_start.unwrap_or(s.doc.scene.frame_start as f32);
    let name = path.file_stem().map_or("Motion".into(), |f| f.to_string_lossy().to_string());
    let how = retarget::How { start, step, strong, in_place: p.in_place, hands: p.hands.unwrap_or(true), face: p.face.unwrap_or(true), name };
    let done = retarget::apply(s, &rig, &m, &how)?;

    let look = done.eyes.clone();
    let mut added = None;
    if p.add_camera {
        added = Some(add_camera(s, &m, &done, &clip, start, step)?);
    }
    s.progress(0.95, "drawing the check")?;
    // six moments: the film with the points, and the character from the same side
    let shown = clip.frames.len();
    let mut tiles = vec![];
    for k in 0..6 {
        let i = (k * (shown - 1) + 2) / 5;
        let mut a = rgb(&*film.at((from + i as f32 / fps) as f64)?);
        if !clip.frames[i].marks.at.is_empty() {
            draw_person(&mut a, &clip.frames[i].marks);
        }
        let h = 300;
        let w = (a.width() * h / a.height()).clamp(60, 420);
        tiles.push(image::imageops::resize(&a, w, h, image::imageops::FilterType::Triangle));
        let e = s.eval_at(start + i as f32 * step);
        let body = views::Body::of(&s.doc, &e, Some(&done.meshes));
        let eye = views::Eye { view: look[i].inverse(), focal: m.focal * h as f32 / clip.size[1] as f32, flat: false, size: glam::uvec2(w, h) };
        tiles.push(views::draw(&body, &eye, [92, 98, 110]).picture);
    }
    let file = pictures::store(&image::DynamicImage::ImageRgb8(views::sheet(&tiles, 4)).to_rgba8(), p.picture.as_deref(), "motion")?;
    let end = start + (m.figures.len() - 1) as f32 * step;
    if end > s.doc.scene.frame_end as f32 {
        s.note(format!("the motion ends at frame {end}, after the end of the scene ({}); scene.set {{\"frame_end\": {end}}} shows all of it", s.doc.scene.frame_end));
    }
    let found = m.figures.iter().filter(|f| f.seen).count();
    let num = super::super::num;
    Ok(json!({
        "character": rig, "action": done.action, "frames": [start, end], "keyed_bones": done.bones, "expressions": done.expressions,
        "people": clip.people.len(), "followed": clip.followed + 1, "seen_in": format!("{found} of {}", m.figures.len()),
        "steps": done.steps, "sliding_cm": num(done.slide * 100.0), "miss_percent": num(m.miss * 100.0),
        "camera": { "move": format!("{:?}", m.camera).to_lowercase(), "looks_down": num(m.tilt.to_degrees()), "lens": num(m.focal / long * 36.0), "object": added },
        "picture": file, "next": "look at the picture; film.render or render.image shows the motion, anim.* and pose.* change it"
    }))
}

/// The armature that shall move.
fn character(s: &mut Session, name: Option<&str>) -> Result<String> {
    let doc = &s.doc;
    let is = |n: &str| matches!(doc.objects.get(n).map(|o| &o.data), Some(ObjectData::Armature(_)));
    // the armature itself, or the one that a mesh follows
    let behind = |n: &str| -> Option<String> {
        let o = doc.objects.get(n)?;
        let by = o.modifiers.iter().find_map(|m| if let ModifierKind::Armature { object: Some(a), .. } = &m.kind { Some(a.as_str()) } else { None });
        [Some(n), by, o.parent.as_deref()].into_iter().flatten().find(|a| is(a)).map(String::from)
    };
    if let Some(n) = name {
        doc.object(n)?;
        return behind(n).ok_or_else(|| Error::invalid(format!("\"{n}\" has no skeleton; character.rig {{\"object\": \"{n}\"}} gives it one")));
    }
    if let Some(a) = doc.selection.active.iter().chain(doc.selection.objects.iter()).find_map(|n| behind(n)) {
        return Ok(a);
    }
    let all: Vec<String> = doc.objects.keys().filter(|n| is(n)).cloned().collect();
    match all.len() {
        1 => Ok(all[0].clone()),
        0 => {
            let r = s.sub("armature.add", json!({ "preset": "human" }))?;
            r["armature"].as_str().or(r["object"].as_str()).or(r["name"].as_str()).map(String::from).ok_or_else(|| Error::other("armature.add gave no name"))
        }
        _ => Err(Error::invalid(format!("which character? Pass `character`: {}", all.join(", ")))),
    }
}

fn add_camera(s: &mut Session, m: &motion::Motion, done: &retarget::Done, clip: &Clip, start: f32, step: f32) -> Result<String> {
    let long = clip.size[0].max(clip.size[1]) as f32;
    let name = unique_name("Film Camera", |n| s.doc.objects.contains_key(n) || s.doc.cameras.contains_key(n));
    s.doc.cameras.insert(name.clone(), std::sync::Arc::new(Camera { lens: m.focal / long * 36.0, sensor_width: 36.0, ..Default::default() }));
    s.doc.add_object(&name, Object::new(ObjectData::Camera(name.clone())));
    let place = |e: &Affine3A| { let (_, q, t) = e.to_scale_rotation_translation(); Affine3A::from_rotation_translation(q, t) };
    s.set_matrix_world(&name, place(&done.eyes[0]))?;
    if m.camera != CameraMove::Fixed {
        s.doc.object_mut(&name)?.rotation_mode = RotationMode::Quaternion;
        let mut last = Quat::IDENTITY;
        let a = s.doc.ensure_action(Kind::Object, &name)?;
        for (i, e) in done.eyes.iter().enumerate() {
            let (_, q, t) = place(e).to_scale_rotation_translation();
            let q = if q.dot(last) < 0.0 { -q } else { q };
            last = q;
            retarget::key(a, "location", start + i as f32 * step, &t.to_array(), Interpolation::Bezier);
            retarget::key(a, "rotation_quaternion", start + i as f32 * step, &[q.w, q.x, q.y, q.z], Interpolation::Bezier);
        }
        a.fcurves.iter_mut().for_each(|c| c.update_handles());
    }
    if s.doc.scene.camera.is_none() {
        s.doc.scene_mut().camera = Some(name.clone());
    }
    Ok(name)
}
