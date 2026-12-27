//! From a picture or words to a finished model, on this computer: [`genga_gen`] as operators.
//!
//! The generator gives a dense mesh of triangles that roughly looks like the picture. What makes it
//! usable happens here: only the outer skin stays, stray parts go, the surface is rebuilt with even quads
//! (or lighter triangles where quads do not fit), colours and details are baked, corrected by the
//! picture and painted from it, and the result stands on the ground, faces the front and has the size
//! that was asked for.

use super::mesh::remake::{self, BakeOptions, Baked, Look, Map};
use crate::{
    pictures::{Shot, sheet, shot, store},
    *,
};
use image::RgbaImage;
use genga_core::{
    glam::{Affine3A, Mat3A, Quat, Vec2, Vec3, vec2, vec3},
    *,
};
use genga_gen::{
    engine::{self, Order, Quality, Words},
    likeness::{self, Eye, Likeness, Shape},
    paint,
    picture::{self, Prepared},
    setup::{self, Pack},
};
use genga_geo::{bake::Layout, bvh::MeshBvh, repair};
use rayon::prelude::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

mod drawing;
mod guided;

pub(crate) fn register(r: &mut Registry) {
    r.op("gen.status", status).read_only();
    r.op("gen.setup", set_up);
    r.op("gen.model", model);
    r.op("gen.variants", variants);
    r.op("gen.scene", scene);
    r.op("gen.texture", texture);
    r.op("gen.refine", refine);
    r.op("gen.from_scene", from_scene);
    r.op("gen.image", words);
    r.op("gen.repaint", drawing::repaint);
    r.op("gen.motion", drawing::motion);
}

// ---------------------------------------------------------------- installing

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(super) enum QualityP {
    /// two to four minutes, 4 GB of graphics memory: right for most things
    #[default]
    Draft,
    /// finer shape and textures, 10 to 20 minutes, 6 GB of graphics memory
    Good,
    /// more steps and larger textures, 20 minutes and more
    Best,
}
impl From<QualityP> for Quality {
    fn from(q: QualityP) -> Quality {
        match q {
            QualityP::Draft => Quality::Draft,
            QualityP::Good => Quality::Good,
            QualityP::Best => Quality::Best,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum What {
    /// models from pictures (default)
    #[default]
    #[serde(alias = "model", alias = "picture")]
    Draft,
    /// also the qualities good and best
    #[serde(alias = "best")]
    Good,
    /// a subject in another pose and from other sides, for asset.create
    #[serde(alias = "pose")]
    Views,
    /// all that asset.create needs: draft, views and words
    Asset,
    /// pictures from words, for gen.image, and gen.repaint
    #[serde(alias = "image", alias = "repaint")]
    Words,
    /// the drawings between two pictures, for gen.motion
    #[serde(alias = "movement")]
    Motion,
    /// the movement of a scene as drawn film, for gen.motion with "guide"
    #[serde(alias = "guide")]
    Guided,
    All,
}
impl What {
    fn packs(self) -> Vec<Pack> {
        match self {
            What::Draft => vec![Pack::Draft],
            What::Good => vec![Pack::Good],
            What::Words => vec![Pack::Words],
            What::Views => vec![Pack::Views],
            What::Asset => vec![Pack::Draft, Pack::Views, Pack::Words],
            What::Motion => vec![Pack::Motion],
            What::Guided => vec![Pack::Guided],
            What::All => vec![Pack::Good, Pack::Words, Pack::Views, Pack::Motion, Pack::Guided],
        }
    }
}
/// What is installed for making models, pictures and drawn movement, the graphics card, and free space.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Status {}
fn status(_: &mut Session, _: Status) -> Result<Value> {
    let home = setup::home();
    let of = |p: Pack| {
        let m = setup::missing(&home, &[p]);
        if m.is_empty() { json!("ready") } else { json!(format!("not installed: {} to download, see gen.setup {{\"for\": \"{}\"}}", setup::size(m.iter().map(|f| f.bytes).sum()), p.name())) }
    };
    let card = engine::card(&home);
    Ok(json!({
        "picture_to_model": of(Pack::Draft),
        "quality_good_and_best": of(Pack::Good),
        "words_to_picture": of(Pack::Words),
        "picture_to_neutral_views": of(Pack::Views),
        "pictures_to_movement": of(Pack::Motion),
        "scene_to_drawn_film": of(Pack::Guided),
        "supported": setup::supported().map_or_else(|e| json!(e.to_string()), |()| json!(true)),
        "graphics_card": card.map_or(json!("no NVIDIA card found; one with 6 GB or more is needed"), |c| json!({ "name": c.name, "memory_mb": c.total, "free_mb": c.free })),
        "free_main_memory_mb": engine::main_memory(&home),
        "folder": home.display().to_string(),
        "free_disk": setup::free_space(&home).map(setup::size),
    }))
}
/// Install the generators: lists what will be downloaded, from where, how big and under which licence.
/// Nothing is loaded before `confirm` is true. Stops and goes on where it stopped; checksums are checked.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetUp {
    /// draft: models from pictures; good: also the finer qualities; words: painted pictures; views: figures in a neutral pose from all sides, for asset.create (5 GB, and 3 shared with words); motion: drawn movement out of one or two pictures (27 GB); guided: the movement of a scene as drawn film (28 GB, 5 of them shared with motion); all
    #[serde(default, rename = "for", alias = "quality")]
    what: What,
    /// true: download now. The person who uses this computer should have seen the list and the licences
    #[serde(default)]
    confirm: bool,
    /// folder that has the files already, instead of the network
    from: Option<String>,
}
fn set_up(s: &mut Session, p: SetUp) -> Result<Value> {
    let home = setup::home();
    setup::supported()?;
    let packs = p.what.packs();
    let mut need = setup::missing(&home, &packs);
    let openmp = setup::openmp(&home);
    let list: Vec<Value> = setup::FILES.iter().filter(|f| f.is_for(&packs)).chain(openmp).map(|f| json!({ "what": f.what, "from": f.url, "size": setup::size(f.bytes), "licence": f.licence, "here": f.is_here(&home) })).collect();
    // asset.create also gives people their skeleton: three small networks that find joints, hands and faces
    let joints: Vec<_> = if matches!(p.what, What::Asset) { genga_vision::models::MODELS.iter().filter(|m| m.used_for.contains("character.rig")).collect() } else { vec![] };
    let list: Vec<Value> = list.into_iter().chain(joints.iter().map(|m| json!({ "what": m.name, "from": m.url, "size": setup::size(m.bytes), "licence": format!("{}; {}", m.license, m.data), "here": m.ready() }))).collect();
    let joints: Vec<_> = joints.into_iter().filter(|m| !m.ready()).collect();
    let bytes = need.iter().map(|f| f.bytes).sum::<u64>() + joints.iter().map(|m| m.bytes).sum::<u64>();
    if need.is_empty() && openmp.is_none() && joints.is_empty() {
        return Ok(json!({ "ready": true, "files": list, "folder": home.display().to_string() }));
    }
    if !p.confirm {
        return Ok(json!({
            "ready": false, "files": list, "download": setup::size(bytes), "folder": home.display().to_string(),
            "free_disk": setup::free_space(&home).map(setup::size),
            "next": "show this list with its licences to the person who decides, then call gen.setup again with \"confirm\": true. The download can be stopped and goes on later",
        }));
    }
    // small ones first: a wrong network or a full disk shows at once
    need.sort_by_key(|f| f.bytes);
    let from = p.from.map(|f| s.doc.resolve_path(&f));
    let mut before = 0;
    for f in &need {
        setup::fetch(f, &home, from.as_deref(), &mut |have, what| s.progress((before + have) as f32 / bytes.max(1) as f32 * 0.99, &format!("{what}: {} of {}", setup::size(before + have), setup::size(bytes))).is_ok())?;
        before += f.bytes;
    }
    for m in &joints {
        if let Some(file) = from.as_ref().map(|d| d.join(m.url.rsplit('/').next().unwrap_or_default())).filter(|f| f.is_file()) {
            m.adopt(&file)?;
        }
        m.fetch(&mut |have| s.progress((before + have) as f32 / bytes.max(1) as f32 * 0.99, &format!("{}: {} of {}", m.name, setup::size(before + have), setup::size(bytes))).is_ok())?;
        before += m.bytes;
    }
    if openmp.is_some() {
        setup::fetch_openmp(&home, &mut |_, w| s.progress(0.99, w).is_ok())?;
    }
    _ = std::fs::remove_dir(home.join("download"));
    Ok(json!({ "ready": true, "loaded": setup::size(bytes), "folder": home.display().to_string(), "next": match p.what { What::Words => "gen.image {\"prompt\": \"...\"} or gen.repaint {\"prompt\": \"...\"}", What::Motion => "gen.motion {\"from\": \"key1.png\", \"to\": \"key2.png\", \"prompt\": \"...\"}", What::Guided => "film.guides {\"shot\": \"...\", \"path\": \"guides/shot1\", \"width\": 1664, \"fps\": 24}, gen.repaint for its key pictures, then gen.motion {\"guide\": \"guides/shot1\", \"keys\": {\"1\": \"key1.png\"}, \"prompt\": \"...\"}", _ => "gen.model {\"image\": \"photo.png\"}" } }))
}

// ---------------------------------------------------------------- pictures as input

/// From where a picture shows the subject.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Angle {
    /// degrees around the subject: 0 front, 90 its left side, 180 back, 270 its right side
    Degrees(f32),
    /// "front", "back", "left", "right" (the sides of the subject itself), "front_left"...
    Name(String),
}
impl Angle {
    fn radians(&self) -> Result<f32> {
        const NAMES: [(&str, f32); 8] = [("front", 0.0), ("front_left", 45.0), ("left", 90.0), ("back_left", 135.0), ("back", 180.0), ("back_right", 225.0), ("right", 270.0), ("front_right", 315.0)];
        match self {
            Angle::Degrees(d) if d.is_finite() => Ok(d.to_radians()),
            Angle::Degrees(_) => Err(Error::invalid("\"angle\" is not a number")),
            Angle::Name(n) => {
                let k = n.to_lowercase().replace([' ', '-'], "_");
                NAMES.iter().find(|x| x.0 == k || (k == "side" && x.0 == "left")).map(|x| x.1.to_radians()).ok_or_else(|| Error::not_found("angle", n, NAMES.iter().map(|x| x.0)))
            }
        }
    }
}
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Picture {
    /// file, or name of an image in the document
    Path(String),
    Seen {
        path: String,
        angle: Option<Angle>,
        /// for what is alike on both sides, as animals are: the picture shows the other side as well, mirrored
        #[serde(default)]
        mirror: bool,
    },
}
impl Picture {
    fn path(&self) -> &str {
        match self {
            Picture::Path(p) | Picture::Seen { path: p, .. } => p,
        }
    }
    fn angle(&self) -> Result<Option<f32>> {
        match self {
            Picture::Seen { angle: Some(a), .. } => a.radians().map(Some),
            _ => Ok(None),
        }
    }
}
struct Input {
    prepared: Prepared,
    angle: Option<f32>,
    /// it is the mirrored one of this input
    mirror_of: Option<usize>,
}
impl Input {
    /// Where to look for its camera, when the front of the model is at the angle `front`.
    fn azimuth(&self, front: f32, seen: &[Option<Likeness>]) -> Option<f32> {
        match self.mirror_of {
            Some(k) => seen[k].map(|l| 2.0 * front - l.eye.azimuth),
            None => self.angle.map(|a| a + front),
        }
    }
    /// The generator saw only the first picture: how bright the other sides are is its guess.
    fn keep(&self, k: usize) -> f32 {
        if self.mirror_of.unwrap_or(k) == 0 { 0.8 } else { 0.3 }
    }
    /// How much it counts against the others: the face is in the first picture.
    fn counts(&self, k: usize) -> f32 {
        if self.mirror_of.unwrap_or(k) == 0 { 8.0 } else { 1.0 }
    }
}
pub(super) fn load(s: &Session, path: &str) -> Result<RgbaImage> {
    if let Some(i) = s.doc.images.get(path) {
        if !i.packed.is_empty() {
            return picture::decode(&i.packed).map_err(|e| Error::invalid(format!("the image \"{path}\" cannot be read: {e}")));
        }
        return picture::read(&s.doc.resolve_path(&i.filepath));
    }
    let at = s.doc.resolve_path(path);
    if !at.is_file() {
        return Err(Error::invalid(format!("there is no picture at {}. Pass a PNG, JPEG or WebP file, or make one with gen.image {{\"prompt\": \"...\"}}", at.display())));
    }
    picture::read(&at)
}
/// With alpha, unlike [`store`].
fn save(i: &RgbaImage, name: &str) -> Result<PathBuf> {
    let at = store(&RgbaImage::new(1, 1), None, name)?;
    i.save_with_format(&at, image::ImageFormat::Png).map_err(|e| Error::other(format!("{}: {e}", at.display())))?;
    Ok(at)
}
/// The first of the pictures that a generator made; the files go.
fn take(files: &[PathBuf]) -> Result<RgbaImage> {
    let i = files.first().ok_or_else(|| Error::other("the generator made no picture")).and_then(|f| picture::read(f));
    files.iter().for_each(|f| _ = std::fs::remove_file(f));
    i
}
/// Give the graphics memory of the renderer back; it starts again by itself when it is needed.
pub(super) fn free_card(s: &mut Session) {
    drop(s.take_renderer());
}
/// The picture with its background removed.
pub(super) fn cut(s: &mut Session, i: RgbaImage, from: f32, to: f32) -> Result<RgbaImage> {
    if picture::has_cutout(&i) {
        return Ok(i);
    }
    if let Some(c) = picture::unkey(&i) {
        return Ok(c);
    }
    free_card(s);
    let (a, b) = (save(&i, "input")?, std::env::temp_dir().join("genga").join(format!("cutout-{}.png", std::process::id())));
    let r = engine::cutout(&a, &b, &mut |f, w| s.progress(from + (to - from) * f, w).is_ok()).and_then(|()| picture::read(&b));
    _ = std::fs::remove_file(&a);
    _ = std::fs::remove_file(&b);
    // the program moves the subject to the middle
    r.map(|c| picture::in_place(&i, &c).unwrap_or(c))
}
/// Four pictures on white at once: loading the model takes longer than using it.
pub(super) fn cut_all(s: &mut Session, mut all: Vec<RgbaImage>, from: f32, to: f32) -> Result<Vec<RgbaImage>> {
    // on a plain colour no program is needed
    all.iter_mut().for_each(|i| if let Some(c) = picture::unkey(i) { *i = c });
    if all.len() > 4 {
        let rest = all.split_off(4);
        let mut done = cut_all(s, all, from, (from + to) * 0.5)?;
        done.extend(cut_all(s, rest, (from + to) * 0.5, to)?);
        return Ok(done);
    }
    let side = all.iter().map(|i| i.width().max(i.height())).max().unwrap_or(0);
    let at = |k: usize| ((k as u32 % 2) * side, (k as u32 / 2) * side);
    if (2..=4).contains(&all.len()) && !all.iter().any(picture::has_cutout) {
        let mut sheet = RgbaImage::from_pixel(side * 2, side * if all.len() > 2 { 2 } else { 1 }, image::Rgba([255; 4]));
        for (k, i) in all.iter().enumerate() {
            image::imageops::replace(&mut sheet, i, at(k).0 as i64, at(k).1 as i64);
        }
        let size = sheet.dimensions();
        let cut = cut(s, sheet, from, to)?;
        let parts: Vec<RgbaImage> = all.iter().enumerate().map(|(k, i)| image::imageops::crop_imm(&cut, at(k).0, at(k).1, i.width(), i.height()).to_image()).collect();
        // each of them has to be there
        let there = |i: &RgbaImage| i.pixels().filter(|p| p[3] > 200).count() > i.pixels().len() / 50;
        if cut.dimensions() == size && parts.iter().all(there) {
            return Ok(parts);
        }
    }
    let n = all.len().max(1) as f32;
    all.into_iter().enumerate().map(|(k, i)| cut(s, i, from + (to - from) * k as f32 / n, from + (to - from) * (k + 1) as f32 / n)).collect()
}
/// Read, cut out and centre pictures. Says what is wrong with them.
fn inputs(s: &mut Session, image: Option<&String>, images: &[Picture], to: f32) -> Result<Vec<Input>> {
    let all: Vec<Picture> = image.map(|i| Picture::Path(i.clone())).into_iter().chain(images.iter().cloned()).collect();
    if all.is_empty() {
        return Err(Error::invalid("give \"image\": a file with one thing in it, or \"images\": [{\"path\": \"front.png\", \"angle\": \"front\"}, {\"path\": \"back.png\", \"angle\": \"back\"}]"));
    }
    if all.len() > 8 {
        return Err(Error::invalid(format!("{} pictures are too many; front, back and two sides are best, 8 the most", all.len())));
    }
    let mut out = vec![];
    for (k, p) in all.iter().enumerate() {
        let angle = p.angle()?;
        let i = load(s, p.path())?;
        let (a, b) = (to * k as f32 / all.len() as f32, to * (k + 1) as f32 / all.len() as f32);
        let prepared = picture::prepare(&cut(s, i, a, b)?, None).map_err(|e| if all.len() > 1 { Error::invalid(format!("{}: {e}", p.path())) } else { e })?;
        for w in &prepared.warnings {
            s.note(if all.len() > 1 { format!("{}: {w}", p.path()) } else { w.clone() });
        }
        if k > 0 && angle.is_none() {
            return Err(Error::invalid(format!("say from where \"{}\" shows the subject: {{\"path\": \"{}\", \"angle\": \"back\"}}", p.path(), p.path())));
        }
        let mirrored = matches!(p, Picture::Seen { mirror: true, .. }).then(|| Prepared { picture: image::imageops::flip_horizontal(&prepared.picture), ..prepared.clone() });
        out.push(Input { prepared, angle, mirror_of: None });
        if let Some(prepared) = mirrored {
            out.push(Input { prepared, angle: angle.map(|a| -a), mirror_of: Some(out.len() - 1) });
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- the raw model

/// What the generator made, with Z up and the front to -Y.
struct Raw {
    doc: Doc,
    look: Look,
    shape: Shape,
}
fn read_raw(path: &Path) -> Result<Raw> {
    let doc = genga_io::import_at(path, &genga_io::ImportOptions { scale: 1.0, toon: false }, 24.0)?.doc;
    let mut t = Session::with(doc);
    let names: Vec<String> = t.doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Mesh(_))).map(|(n, _)| n.clone()).collect();
    let look = remake::look_of(&mut t, &names)?;
    if look.mesh.indices.is_empty() {
        return Err(Error::other("the generator made an empty model; try another \"seed\", or a picture that shows the subject larger"));
    }
    let shape = shape_of(&t.doc, &look);
    Ok(Raw { doc: t.doc.clone(), look, shape })
}
/// Of a raw model file, and of an object, for [`sides`].
pub(super) fn raw_shape(path: &Path) -> Result<Shape> {
    Ok(read_raw(path)?.shape)
}
/// How many degrees beside the front the eye of the only picture is. The generator knows the front of most things,
/// but one that the picture does not show is none: then it is the side that is seen best. `vehicle`: left and right
/// are alike, and of its two ends a picture shows the front.
pub(super) fn ahead(shape: &Shape, eye: &Eye, vehicle: bool) -> Option<f32> {
    if !vehicle {
        let a = (eye.azimuth.to_degrees() + 180.0).rem_euclid(360.0) - 180.0;
        return Some(if a.abs() < 88.0 { a } else { (a + 45.0).rem_euclid(90.0) - 45.0 });
    }
    let m = genga_core::Mesh::from_polygons(shape.pos.clone(), &shape.tri, &[]).ok()?;
    let error = |axis| repair::symmetry(&m, axis).map(|s| s.error);
    let front = if error(1)? * 1.6 < error(0)? { std::f32::consts::FRAC_PI_2 } else { 0.0 };
    let a = (eye.azimuth - front).to_degrees();
    // the nearer end, between a quarter turn to the left and to the right
    Some((a + 90.0).rem_euclid(180.0) - 90.0)
}
pub(super) fn object_shape(s: &mut Session, object: &str) -> Result<Shape> {
    let look = remake::look_of(s, &[object.to_string()])?;
    Ok(shape_of(&s.doc, &look))
}
fn shape_of(doc: &Doc, look: &Look) -> Shape {
    Shape { pos: look.mesh.positions.to_vec(), tri: look.mesh.indices.to_vec(), color: remake::look_colors(doc, look) }
}
/// How strong a colour is, 0 = grey.
pub(super) fn chroma(c: Vec3) -> f32 {
    let l = likeness::lab(c);
    l.y.hypot(l.z)
}
/// Now and then the generator takes everything for metal, skin and cloth as well. Bare metal has no strong colour.
fn all_metal(raw: &Raw) -> bool {
    let size = |t: &[u32; 3]| { let [a, b, c] = t.map(|v| raw.shape.pos[v as usize]); (b - a).cross(c - a).length() };
    let (mut all, mut metal, mut strong) = (0.0, 0.0, 0.0);
    for ((t, m), c) in raw.shape.tri.iter().zip(remake::look_values(&raw.doc, &raw.look, "Metallic")).zip(&raw.shape.color) {
        let a = size(t);
        all += a;
        metal += if m.x > 0.5 { a } else { 0.0 };
        strong += if chroma(*c) > 20.0 { a } else { 0.0 };
    }
    metal > all * 0.9 && strong > all * 0.2
}
/// How good a raw model is.
pub(super) struct Judged {
    /// how many parts there are that do not touch
    pub parts: usize,
    /// how well its outline fits the pictures from the front and from one side
    pub front: f32,
    pub side: f32,
    /// how alike the head is inside its outline, where the picture with less agreement counts
    pub inside: Option<f32>,
    pub all_metal: bool,
}
/// `facing`: the first picture shows the front, and the side is a quarter turn from there. `head`: there is one to
/// compare.
pub(super) fn quality_of(path: &Path, front: &RgbaImage, side: Option<&RgbaImage>, facing: bool, head: bool) -> Result<Judged> {
    let raw = read_raw(path)?;
    let first = likeness::fit(&raw.shape, front);
    // the generator looks at a view that is not from the front as one, and puts the front where it belongs
    let ahead = if facing { first.map(|l| l.eye.azimuth) } else { Some(0.0) };
    let quarter = std::f32::consts::FRAC_PI_2;
    let beside = side.and_then(|i| [quarter, -quarter].into_iter().filter_map(|a| likeness::fit_near(&raw.shape, i, Some(ahead? + a))).max_by(|a, b| a.overlap.total_cmp(&b.overlap)));
    let mut looks: Vec<(RgbaImage, Likeness)> = first.map(|l| (front.clone(), l)).into_iter().collect();
    // a head that is turned looks right from one side and wrong from the other; the side of a figure on two legs
    // is painted too freely to compare faces
    if let (Some(i), Some(l), false) = (side, beside, facing) {
        let other = image::imageops::flip_horizontal(i);
        looks.push((i.clone(), l));
        looks.extend(likeness::fit_near(&raw.shape, &other, Some(-l.eye.azimuth)).map(|l| (other, l)));
    }
    let alike = |(i, l): &(RgbaImage, Likeness)| genga_gen::faces::alike(i, &likeness::look(&raw.shape, &l.eye, i.width()));
    let inside = looks.iter().filter(|_| head).filter_map(alike).min_by(f32::total_cmp);
    Ok(Judged { parts: parts_of(&clean(&raw, None)?), front: first.map_or(0.0, |l| l.overlap), side: if side.is_some() { beside.map_or(0.0, |l| l.overlap) } else { 1.0 }, inside, all_metal: all_metal(&raw) })
}
pub(super) fn parts_of(m: &Mesh) -> usize {
    genga_geo::loose::parts(m, m.bounds().size().length() * remake::FLOATS).len()
}
/// Views of a raw model with the side that each really shows: a painter who is asked for the left one may draw
/// the right one. Those that do not fit the shape are left out.
/// With the camera of each.
pub(super) fn sides(shape: &Shape, views: &[(PathBuf, &'static str)]) -> Result<Vec<(PathBuf, &'static str, Eye)>> {
    let first = likeness::fit(shape, &picture::read(&views[0].0)?).ok_or_else(|| Error::other("the model could not be compared with its picture"))?;
    let angle = |side: &str| Angle::Name(side.into()).radians();
    // without a side the front is where the generator put it
    let front = if views[0].1.is_empty() { 0.0 } else { first.eye.azimuth - angle(views[0].1)? };
    let mut out = vec![(views[0].0.clone(), views[0].1, first.eye)];
    for (file, side) in &views[1..] {
        let i = picture::read(file)?;
        let other = match *side { "left" => &["left", "right"][..], "right" => &["right", "left"], "front_left" => &["front_left", "front_right"], s => &[s][..] };
        let mut best: Option<(&'static str, Likeness)> = None;
        for o in other.iter().copied() {
            if let Some(l) = likeness::fit_near(shape, &i, Some(front + angle(o)?)).filter(|l| l.overlap > 0.6 && best.is_none_or(|b| l.score > b.1.score)) {
                best = Some((o, l));
            }
        }
        out.extend(best.map(|(o, l)| (file.clone(), o, l.eye)));
    }
    Ok(out)
}
/// How far a shape is from a picture inside a square of it (left, top and side in pixels), when it may move and grow a
/// little there: colours, and where only one of both is counts as another colour. 0 = the same, 1 = nothing in common.
pub(super) fn apart(shape: &Shape, eye: &Eye, i: &RgbaImage, at: [f32; 3]) -> f32 {
    const N: i32 = 96;
    let made = likeness::look(shape, eye, i.width());
    let color = |i: &RgbaImage, p: Vec2| -> Option<Vec3> {
        if p.x < 0.0 || p.y < 0.0 || p.x >= i.width() as f32 || p.y >= i.height() as f32 {
            return None;
        }
        let p = i.get_pixel(p.x as u32, p.y as u32);
        (p[3] > 128).then(|| likeness::lab(genga_core::color::srgb8_to_linear([p[0], p[1], p[2]]).into()))
    };
    let middle = vec2(at[0], at[1]) + at[2] * 0.5;
    let place = |k: i32| middle + (vec2((k % N) as f32, (k / N) as f32) + 0.5 - N as f32 * 0.5) * at[2] / N as f32;
    let shown: Vec<Option<Vec3>> = (0..N * N).map(|k| color(i, place(k))).collect();
    let step = at[2] * 0.015;
    let tries: Vec<(f32, Vec2)> = [0.92, 0.96, 1.0, 1.04, 1.08].into_iter().flat_map(|k| (0..81).map(move |j| (k, vec2((j % 9 - 4) as f32, (j / 9 - 4) as f32) * step))).collect();
    tries.par_iter().map(|(k, d)| {
        let (mut sum, mut n) = (0.0, 0.0f32);
        for (j, a) in shown.iter().enumerate() {
            match (a, color(&made, middle + (place(j as i32) - middle) * *k + *d)) {
                (None, None) => continue,
                (Some(a), Some(b)) => sum += ((*a - b).abs().dot(vec3(0.5, 1.0, 1.0)) / 45.0).min(1.0),
                _ => sum += 1.0,
            }
            n += 1.0;
        }
        sum / n.max(1.0)
    }).min_by(f32::total_cmp).unwrap_or(1.0)
}
/// The outer surface as one closed mesh: inner walls, crumbs and the shadow that became a floor are gone.
fn clean(raw: &Raw, seen: Option<(&Eye, &RgbaImage)>) -> Result<Mesh> {
    let m = Mesh::from_polygons(raw.look.mesh.positions.to_vec(), &raw.look.mesh.indices, &[])?;
    // generated walls have an inner and an outer side, a hair apart
    let m = genga_geo::remesh::outside(&m, m.bounds().size().max_element().max(1e-6) / 240.0, 0.9)?;
    // and where it is open at a sleeve or the neck the inner side is still there, as large as the skin
    let m = repair::drop_hidden(&m).0;
    let (mut m, _) = repair::drop_crumbs(&m, 0.03);
    if let Some((eye, picture)) = seen {
        m = cut_floor(m, eye, picture);
    }
    let (m, _) = repair::repair(&m, &repair::Repair { crumbs: 0.02, spikes: true, holes: Some(0) });
    if m.face_count() == 0 {
        return Err(Error::other("nothing was left of the model after cleaning; try another \"seed\""));
    }
    Ok(m)
}
/// A light mesh for the cleaned surface: even quads, or triangles where thin parts and small holes
/// would tear or fold at this size of face, and everywhere without `quads`.
fn lay(old: &Mesh, faces: usize, mirror: Option<(usize, f32)>, quads: bool) -> Result<Mesh> {
    let area: f32 = (0..old.face_count()).map(|f| old.face_normal_raw(f).length() * 0.5).sum();
    let side = (area / faces.max(1) as f32).sqrt();
    // what is smaller than a face cannot be laid with faces: small holes close, gaps fill
    let calm = genga_geo::remesh::outside(old, (side * 0.5).max(old.bounds().size().max_element() / 400.0), 0.9)?;
    // the number of quads comes out near what is asked for, and `faces` is a budget
    let mut ask = faces;
    for _ in 0..if quads { 3 } else { 0 } {
        let Ok(q) = genga_geo::retopo::retopo(&calm, &genga_geo::retopo::Retopo { faces: ask, mirror, ..Default::default() }) else { break };
        if q.face_count() > faces {
            ask = (ask as f32 * faces as f32 / q.face_count() as f32 * 0.97) as usize;
            continue;
        }
        if genga_geo::retopo::misfit(&q, old) < 0.02 {
            return Ok(q);
        }
        break;
    }
    let light = |m: &Mesh| {
        let t = genga_geo::decimate::collapse(m, (faces as f32 * 2.0 / m.tri_count().max(1) as f32).min(1.0));
        repair::repair(&t, &repair::Repair { crumbs: 0.0, spikes: true, holes: Some(0) }).0
    };
    let mut t = light(old);
    // no hole closes by itself, and where a surface is full of small ones they take all the faces: then without them
    let off = genga_geo::retopo::misfit(&t, old);
    if off > 0.02 {
        let closed = light(&calm);
        if genga_geo::retopo::misfit(&closed, old) < off {
            t = closed;
        }
    }
    t.set_smooth(true);
    Ok(t)
}
/// Shadows on the ground turn into a thin plate under the model. It is one when it is flat, sticks out
/// all around, and the picture shows nothing where it is.
fn cut_floor(m: Mesh, eye: &Eye, picture: &RgbaImage) -> Mesh {
    let b = m.bounds();
    let h = b.size().z;
    // how much of the surface looks up, by height above the ground
    let n = 60;
    let mut up = vec![0f32; n];
    for f in 0..m.face_count() {
        let (c, a) = (m.face_center(f), m.face_normal_raw(f) * 0.5);
        let k = ((c.z - b.min.z) / (h * 0.12) * n as f32) as usize;
        if k < n && a.z > a.length() * 0.8 {
            up[k] += a.z;
        }
    }
    let foot = b.size().x * b.size().y;
    let Some(top) = (0..n).rev().find(|k| up[*k] > foot * 0.06) else { return m };
    let z = b.min.z + (top as f32 + 1.6) / n as f32 * h * 0.12;
    // the points of the plate that nothing stands on: does the picture show the subject there?
    let (w, ph) = (picture.width() as f32, picture.height() as f32);
    let (mut out, mut all) = (0, 0);
    for p in m.positions.iter().filter(|p| p.z < z) {
        let q = eye.project(*p);
        all += 1;
        out += !(q.x > 0.0 && q.y > 0.0 && q.x < 1.0 && q.y < 1.0 && picture.get_pixel((q.x * w) as u32, (q.y * ph) as u32)[3] > 100) as usize;
    }
    if all == 0 || (out as f32) < all as f32 * 0.3 {
        return m;
    }
    let all = vec![true; m.face_count()];
    match genga_geo::edit::bisect(&m, &all, Vec3::Z * z, Vec3::Z, genga_geo::edit::Clear::Below, true) {
        Ok(e) if e.mesh.face_count() > m.face_count() / 4 => e.mesh,
        _ => m,
    }
}

// ---------------------------------------------------------------- from raw to finished

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(super) enum Style {
    /// one material with colour, roughness, metal and normal map
    #[default]
    Realistic,
    /// anime cel shading made from the colours
    #[serde(alias = "anime")]
    Toon,
}
struct Finish {
    name: String,
    faces: usize,
    texture: u32,
    height: Option<f32>,
    location: Vec3,
    style: Style,
    symmetric: bool,
    quads: bool,
    keep_raw: bool,
    sheet: bool,
}
struct Finished {
    object: String,
    likeness: Likeness,
    result: Value,
}
/// Bake, correct by the pictures, paint from them. The first picture sets the colours.
struct Paint {
    baked: Baked,
    seen: Vec<Likeness>,
    /// part of the texture that comes from the pictures
    painted: f32,
}
fn paint_over(s: &mut Session, mut baked: Baked, target: &RenderMesh, shape: &Shape, inputs: &[Input], first: Option<Likeness>, settle: bool) -> Result<Paint> {
    let mut seen: Vec<Option<Likeness>> = vec![];
    let mut done = paint::Painted::default();
    let mut painted = 0.0;
    if let Some((_, colors)) = baked.maps.iter_mut().find(|m| m.0 == Map::Color) {
        let layout = Layout::new(target, colors.width());
        for (k, i) in inputs.iter().enumerate() {
            // angles count from the front, which the first picture may have shown to be elsewhere
            let turn = match (seen.first(), inputs[0].angle) {
                (Some(Some(l)), Some(a)) => l.eye.azimuth - a,
                _ => 0.0,
            };
            let l = if k == 0 && first.is_some() { first } else { likeness::fit_near(shape, &i.prepared.picture, i.azimuth(turn, &seen).filter(|_| k > 0)) };
            seen.push(l);
            let Some(l) = l else {
                s.note("a picture could not be matched to the model and was not used");
                continue;
            };
            if k > 0 && l.overlap < 0.6 {
                s.note(format!("picture {} does not fit the shape well (silhouettes overlap {:.0}%), so little of it was used; is its \"angle\" right?", k + 1, l.overlap * 100.0));
            }
            if k == 0 && settle && l.overlap > 0.6 {
                paint::settle(colors, target, &i.prepared.picture, &l.eye);
            }
            if l.overlap > 0.55 {
                paint::project(colors, target, &layout, &i.prepared.picture, &l.eye, i.keep(k), i.counts(k), &mut done);
            }
        }
        painted = done.share(&layout);
        // what counts is the finished model, not the raw one
        for (l, i) in seen.iter_mut().zip(inputs).filter_map(|(l, i)| Some((l.as_mut()?, i))) {
            *l = paint::judge(colors, target, &i.prepared.picture, &l.eye);
        }
    }
    Ok(Paint { baked, seen: seen.into_iter().flatten().collect(), painted })
}
/// How metallic the metal of a model from a picture is.
const METAL: f32 = 0.5;
/// Rotation about the vertical axis that turns the model to the front, when the caller said from where
/// the picture was taken.
fn turned(l: &Likeness, angle: Option<f32>) -> f32 {
    let Some(a) = angle else { return 0.0 };
    let d = a - l.eye.azimuth;
    // the generator aligns models with the axes, so only quarter turns can be wrong
    let q = std::f32::consts::FRAC_PI_2;
    (d / q).round() * q
}
fn finish(s: &mut Session, raw: Raw, inputs: &[Input], o: &Finish, from: f32) -> Result<Finished> {
    let at = |k: f32| from + (1.0 - from) * k;
    s.progress(at(0.0), "Finding the camera of the picture")?;
    let first = &inputs[0];
    let l = likeness::fit(&raw.shape, &first.prepared.picture).ok_or_else(|| Error::other("the model could not be compared with the picture; try another \"seed\""))?;
    if l.eye.fov > 1.15 {
        s.note("the picture has a very strong perspective (taken from close up), so proportions may be off; one taken from further away with zoom works better");
    }
    s.progress(at(0.12), "Cleaning the surface")?;
    let mut old = clean(&raw, Some((&l.eye, &first.prepared.picture)))?;
    // no more parts than the picture shows: the head of a hammer does not float above its handle
    let shown = picture::things(&first.prepared.picture);
    let join = |m: &Mesh| genga_geo::loose::join_parts(m, m.bounds().size().length() * remake::FLOATS, shown);
    if parts_of(&old) > shown {
        let (m, gaps) = join(&old);
        s.note(format!("the generator left {} that floated, now joined with a short bar; another \"seed\" may do without", if gaps.len() == 1 { "a part".into() } else { format!("{} parts", gaps.len()) }));
        old = genga_geo::remesh::outside(&m, m.bounds().size().max_element().max(1e-6) / 240.0, 0.9)?;
    }
    s.progress(at(0.3), "Laying even faces")?;
    let mirror = if o.symmetric { remake::mirror_of(&old) } else { None };
    let new = lay(&old, o.faces, mirror, o.quads)?;
    // thin parts can come off when the faces get larger
    let mut new = join(&repair::drop_crumbs(&new, 0.02).0).0;
    // what stood behind a hidden wall can be hidden as well
    for _ in 0..4 {
        let (m, n) = repair::drop_hidden(&new);
        new = m;
        if n == 0 {
            break;
        }
    }
    // only quads are laid on one half and mirrored
    let mirror = mirror.filter(|_| new.faces().all(|f| f.len() == 4));
    if o.quads && new.faces().any(|f| f.len() == 3) {
        s.note("this shape has parts too thin for even quads, so it is made of triangles, small where the detail is; \"mesh.retopo\" with more faces makes quads");
    }
    // into the document, so that unwrapping and materials work as for every other object
    let data = s.doc.add_mesh(&o.name, new);
    let mut obj = Object::new(ObjectData::Mesh(data));
    obj.location = o.location;
    let name = s.doc.add_object(&o.name, obj);
    s.progress(at(0.5), "Unwrapping")?;
    remake::unwrap(s, &name)?;
    let target = RenderMesh::from_mesh(s.doc.mesh_of(&name)?);
    let span = target.bounds.size().length();
    let baked = remake::bake(s, &raw.doc, &raw.look, &target, &BakeOptions { maps: Map::LOOK.to_vec(), size: o.texture, reach: span * 0.03, far: span, rays: 8, during: (at(0.6), at(0.74)) })?;
    s.progress(at(0.75), "Painting from the picture")?;
    let mut p = paint_over(s, baked, &target, &raw.shape, inputs, Some(l), true)?;
    let l = p.seen.first().copied().unwrap_or(l);
    // the colour of metal in a picture is what it reflects; as full metal it would reflect that once more and be dark
    let color = p.baked.maps.iter().find(|m| m.0 == Map::Color).map(|m| m.1.clone()).filter(|_| all_metal(&raw));
    if let Some((_, i)) = p.baked.maps.iter_mut().find(|m| m.0 == Map::Metallic) {
        let gray = |x: u32, y: u32| color.as_ref().map_or(1.0, |i| { let p = i.get_pixel(x, y); 1.0 - ((chroma(color::srgb8_to_linear([p[0], p[1], p[2]]).into()) - 12.0) / 12.0).clamp(0.0, 1.0) });
        i.enumerate_pixels_mut().for_each(|(x, y, p)| { let k = METAL * gray(x, y); (0..3).for_each(|c| p[c] = (p[c] as f32 * k) as u8) });
    }
    if o.style == Style::Toon {
        // cel shading knows neither roughness nor metal, and small dents make dirty shadows
        p.baked.maps.retain(|m| m.0 == Map::Color);
    }
    // to the front, on the ground, in the right size
    let turn = Mat3A::from_rotation_z(turned(&l, first.angle));
    let m = s.doc.mesh_of_mut(&name)?;
    let b = Aabb::from_points(&m.positions.iter().map(|p| turn * *p).collect::<Vec<_>>());
    let k = o.height.map_or(1.0 / b.size().max_element().max(1e-6), |h| h / b.size().z.max(1e-6));
    let foot = vec3(b.center().x, b.center().y, b.min.z);
    let place = Affine3A::from_scale(Vec3::splat(k)) * Affine3A::from_translation(-foot) * Affine3A::from_mat3(turn.into());
    m.positions = m.positions.iter().map(|p| place.transform_point3(*p)).collect::<Vec<_>>().into();
    if o.height.is_none() {
        s.note(format!("the picture does not tell the real size, so the largest side is 1 m now ({:.2} m high); pass \"height\" in metres", b.size().z * k));
    }
    let (material, images) = remake::dress(s, &name, p.baked)?;
    s.sub("material.assign", json!({ "objects": name, "material": material }))?;
    if o.style == Style::Toon {
        s.sub("material.toon", json!({ "material": material }))?;
    }
    if o.keep_raw {
        let map = s.doc.append(&raw.doc);
        for n in map.values() {
            let world = s.matrix_world(n)?;
            if s.doc.object(n)?.parent.is_none() {
                s.set_matrix_world(n, Affine3A::from_translation(o.location) * place * world)?;
            }
            let x = s.doc.object_mut(n)?;
            (x.hide_viewport, x.hide_render) = (true, true);
        }
    }
    let m = s.doc.mesh_of(&name)?.clone();
    let mut r = json!({
        "object": name, "faces": m.face_count(), "triangles": m.tri_count(), "height": super::num(b.size().z * k),
        "size": super::xyz(b.size() * k), "material": material, "images": images,
        "likeness": report(&l), "from_picture": super::num(p.painted),
    });
    if let Some((axis, _)) = mirror {
        r["symmetry"] = json!(["x", "y"][axis]);
    }
    if p.seen.len() > 1 {
        r["views"] = json!(p.seen.iter().map(report).collect::<Vec<_>>());
    }
    if o.sheet {
        s.progress(at(0.88), "Taking pictures")?;
        r["picture"] = json!(contact(s, &name, inputs, &l, turned(&l, first.angle))?);
    }
    Ok(Finished { object: name, likeness: l, result: r })
}
fn report(l: &Likeness) -> Value {
    let deg = |a: f32| (a.to_degrees() * 10.0).round() / 10.0;
    json!({
        "score": super::num(l.score), "silhouette_overlap": super::num(l.overlap), "color_difference": (l.color * 10.0).round() / 10.0,
        "camera": { "azimuth": deg(l.eye.azimuth), "elevation": deg(l.eye.elevation), "fov": deg(l.eye.fov) },
    })
}
/// The input next to the model: from the same side, front, side, back and three-quarter.
fn contact(s: &mut Session, object: &str, inputs: &[Input], l: &Likeness, turn: f32) -> Result<PathBuf> {
    let n = 400;
    let flat = |i: &RgbaImage| {
        let i = image::imageops::resize(i, n, n, image::imageops::FilterType::Triangle);
        RgbaImage::from_fn(n, n, |x, y| { let p = i.get_pixel(x, y); let a = p[3] as f32 / 255.0; image::Rgba([0, 1, 2, 3].map(|c| if c == 3 { 255 } else { (p[c] as f32 * a + 208.0 * (1.0 - a)) as u8 })) })
    };
    let mut pics: Vec<(String, RgbaImage)> = inputs.iter().take(3).enumerate().map(|(k, i)| (if k == 0 { "picture".into() } else { format!("picture {}", k + 1) }, flat(&i.prepared.picture))).collect();
    let same = Quat::from_rotation_z(turn) * l.eye.direction();
    // alone, not inside of what else stands there
    let mut doc = s.doc.clone();
    let others: Vec<String> = doc.objects.keys().filter(|n| *n != object).cloned().collect();
    for n in others {
        let o = doc.object_mut(&n)?;
        (o.hide_render, o.hide_viewport) = (true, true);
    }
    for (what, from) in [("same side", same), ("front", vec3(0.0, -1.0, 0.12)), ("left side", vec3(1.0, 0.0, 0.12)), ("back", vec3(0.0, 1.0, 0.12)), ("three quarter", vec3(-0.6, -1.0, 0.45))] {
        pics.push((what.into(), shot(s, &doc, &Shot { width: n, height: n, samples: 32, focus: vec![object.into()], from })));
    }
    store(&sheet(&pics, 3), None, "model")
}

/// Create a finished 3D model from a picture, on this computer.
///
/// Give a picture of one thing, all of it visible, on any background. It comes out as a clean object:
/// closed, one material with packed textures, standing on the ground, facing the front (-Y). Even quads
/// where the shape allows, else triangles that are small where the detail is. The back is invented
/// unless you give more views: front, back and sides give much better results. Answers with a picture
/// to judge by, and with how alike it is. Takes two to four minutes (draft).
#[derive(Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Model {
    /// picture file, or name of an image in the document
    image: Option<String>,
    /// several views, the most telling one first: [{"path": "front.png", "angle": "front"}, {"path": "back.png", "angle": "back"}]. The shape comes from the first, the others give colours to the sides they show
    #[serde(default)]
    images: Vec<Picture>,
    name: Option<String>,
    #[serde(default)]
    quality: QualityP,
    /// about how many faces (quads); default: 6000 draft, 15000 good, 30000 best
    faces: Option<usize>,
    /// pixels per side of the textures; default 2048, 4096 for best
    texture: Option<u32>,
    /// metres from the ground to the top; default: the largest side is 1 m
    height: Option<f32>,
    /// another number gives another model
    seed: Option<u64>,
    location: Option<Xyz>,
    #[serde(default)]
    style: Style,
    /// make left and right the same when they nearly are
    #[serde(default = "yes")]
    symmetric: bool,
    /// even quads where the shape allows it; false = always triangles, small where the detail is: better for a face with few faces
    #[serde(default = "yes")]
    quads: bool,
    /// also keep the dense mesh of the generator, hidden
    #[serde(default)]
    keep_raw: bool,
    /// a raw model from an earlier answer ("raw"): only clean it up again, with other settings, without generating
    raw: Option<String>,
    /// take pictures of the result
    #[serde(default = "yes")]
    sheet: bool,
}
fn yes() -> bool {
    true
}
fn finish_of(s: &Session, p: &Model) -> Result<Finish> {
    let q: Quality = p.quality.into();
    let faces = p.faces.unwrap_or(match q { Quality::Draft => 6000, Quality::Good => 15_000, Quality::Best => 30_000 });
    if !(100..=300_000).contains(&faces) {
        return Err(Error::invalid(format!("\"faces\" is {faces}; use 100 to 300000, for example 6000")));
    }
    let texture = p.texture.unwrap_or(if q == Quality::Best { 4096 } else { 2048 });
    if !(256..=8192).contains(&texture) {
        return Err(Error::invalid(format!("\"texture\" is {texture}; use 256 to 8192 pixels, for example 2048")));
    }
    if p.height.is_some_and(|h| !(h > 0.0 && h.is_finite())) {
        return Err(Error::invalid("\"height\" is in metres and must be more than 0"));
    }
    let stem = |f: &str| Path::new(f).file_stem().map(|s| s.to_string_lossy().replace(['_', '-'], " ")).filter(|s| !s.trim().is_empty());
    let first = p.image.as_deref().or_else(|| p.images.first().map(|i| i.path()));
    let name = p.name.clone().or_else(|| first.and_then(stem)).unwrap_or_else(|| "Model".into());
    Ok(Finish { name, faces, texture, height: p.height, location: p.location.map_or(s.doc.scene.cursor_location, |l| l.0), style: p.style, symmetric: p.symmetric, quads: p.quads, keep_raw: p.keep_raw, sheet: p.sheet })
}
/// Run the generator; the raw file is kept in the temporary folder.
pub(super) fn generate(s: &mut Session, i: &RgbaImage, q: Quality, seed: u64, name: &str, from: f32, to: f32) -> Result<(PathBuf, engine::Cost)> {
    free_card(s);
    let input = save(i, "prepared")?;
    let r = engine::model(&Order { picture: &input, quality: q, seed, texture: true }, &mut |f, w| s.progress(from + (to - from) * f, w).is_ok());
    _ = std::fs::remove_file(&input);
    let made = r?;
    let keep = input.with_file_name(format!("raw-{}-{}.glb", name.to_lowercase().replace(|c: char| !c.is_alphanumeric(), "_"), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())));
    std::fs::copy(&made.glb, &keep).map_err(|e| Error::io(&keep, e))?;
    Ok((keep, made.cost))
}
fn model(s: &mut Session, p: Model) -> Result<Value> {
    let o = finish_of(s, &p)?;
    let q: Quality = p.quality.into();
    let inputs = inputs(s, p.image.as_ref(), &p.images, 0.05)?;
    let prepared = save(&inputs[0].prepared.picture, "prepared")?;
    let (raw, cost, from) = match &p.raw {
        Some(r) => {
            let at = s.doc.resolve_path(r);
            if !at.is_file() {
                return Err(Error::invalid(format!("there is no raw model at {}; leave \"raw\" out to make a new one", at.display())));
            }
            (at, None, 0.05)
        }
        None => {
            let (at, cost) = generate(s, &inputs[0].prepared.picture, q, p.seed.unwrap_or(1), &o.name, 0.05, 0.85)?;
            (at, Some(cost), 0.85)
        }
    };
    s.progress(from, "Reading the model")?;
    let f = finish(s, read_raw(&raw)?, &inputs, &o, from)?;
    judge(s, &f.likeness, inputs.len());
    s.sub("object.select", json!({ "objects": f.object }))?;
    let mut r = f.result;
    r["prepared"] = json!(prepared);
    r["raw"] = json!(raw);
    if let Some(c) = cost {
        r["quality"] = json!(q.name());
        r["seconds"] = json!(c.seconds.round());
        r["graphics_memory_mb"] = json!(c.memory);
    }
    Ok(r)
}
/// What to try when it is not alike.
fn judge(s: &mut Session, l: &Likeness, views: usize) {
    if l.overlap < 0.8 {
        s.note(format!("the outline differs from the picture (overlap {:.0}%): look at the picture in the answer, and try another \"seed\", gen.variants, or a picture from a clearer angle", l.overlap * 100.0));
    } else if l.color > 25.0 {
        s.note("the colours differ from the picture; look at the picture in the answer, and try another \"seed\" or gen.refine");
    } else if views == 1 {
        s.note("the sides that the picture does not show are invented; if you have pictures of the back and the sides, add them with \"images\" or gen.refine");
    }
}

/// Make several models from one picture and keep the one that is most alike. For subjects that come out
/// differently each time: animals, characters, plants. Takes `count` times as long as gen.model.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Variants {
    image: String,
    /// how many (default 3, the most 8)
    count: Option<usize>,
    name: Option<String>,
    #[serde(default)]
    quality: QualityP,
    faces: Option<usize>,
    height: Option<f32>,
    /// number of the first; the others follow
    seed: Option<u64>,
    location: Option<Xyz>,
    #[serde(default)]
    style: Style,
}
fn variants(s: &mut Session, p: Variants) -> Result<Value> {
    let count = p.count.unwrap_or(3);
    if !(2..=8).contains(&count) {
        return Err(Error::invalid(format!("\"count\" is {count}; use 2 to 8")));
    }
    let q: Quality = p.quality.into();
    let m = Model { image: Some(p.image), images: vec![], name: p.name, quality: p.quality, faces: p.faces, texture: None, height: p.height, seed: p.seed, location: p.location, style: p.style, symmetric: true, quads: true, keep_raw: false, raw: None, sheet: true };
    let o = finish_of(s, &m)?;
    let inputs = inputs(s, m.image.as_ref(), &[], 0.04)?;
    let mut all: Vec<(u64, PathBuf, Likeness)> = vec![];
    for i in 0..count {
        let seed = p.seed.unwrap_or(1) + i as u64;
        let (a, b) = (0.04 + 0.84 * i as f32 / count as f32, 0.04 + 0.84 * (i + 1) as f32 / count as f32);
        let (raw, _) = generate(s, &inputs[0].prepared.picture, q, seed, &format!("{} {seed}", o.name), a, b)?;
        if let Some(l) = likeness::fit(&read_raw(&raw)?.shape, &inputs[0].prepared.picture) {
            all.push((seed, raw, l));
        }
    }
    all.sort_by(|a, b| b.2.score.total_cmp(&a.2.score));
    let best = all.first().ok_or_else(|| Error::other("none of the models could be compared with the picture"))?;
    let f = finish(s, read_raw(&best.1)?, &inputs, &o, 0.88)?;
    judge(s, &f.likeness, 1);
    s.sub("object.select", json!({ "objects": f.object }))?;
    let mut r = f.result;
    r["ranking"] = json!(all.iter().map(|(seed, raw, l)| json!({ "seed": seed, "score": super::num(l.score), "silhouette_overlap": super::num(l.overlap), "color_difference": (l.color * 10.0).round() / 10.0, "raw": raw })).collect::<Vec<_>>());
    r["next"] = json!("to use another one: gen.model with the same \"image\" and its \"raw\"");
    Ok(r)
}

// ---------------------------------------------------------------- textures for models that exist

/// Where "front" is for an object that was turned.
fn heading(s: &mut Session, object: &str) -> Result<f32> {
    let d = s.matrix_world(object)?.transform_vector3(Vec3::NEG_Y);
    Ok(d.x.atan2(-d.y))
}
/// Give an object baked maps, corrected and painted by pictures, as its new material.
fn repaint(s: &mut Session, object: &str, doc: &Doc, source: &Look, inputs: &[Input], size: u32, reach: f32, settle: bool) -> Result<Value> {
    let m = s.doc.mesh_of(object)?.clone();
    let uv = genga_geo::uv::active_uv(&m);
    let all: Vec<u32> = (0..m.face_count() as u32).collect();
    let bad = m.uv_maps.is_empty() || uv.iter().any(|u| u.x < -0.001 || u.y < -0.001 || u.x > 1.001 || u.y > 1.001) || { let (over, used) = genga_geo::uv::overlap(&m, &uv, &all); over > used * 0.02 };
    if bad {
        remake::unwrap(s, &object)?;
        s.note(format!("\"{object}\" got a new UV map: every place needs its own piece of the texture"));
    }
    let target = remake::look_of(s, &[object.to_string()])?;
    let turn = heading(s, object)?;
    let span = target.mesh.bounds.size().length();
    let baked = remake::bake(s, doc, source, &target.mesh, &BakeOptions { maps: Map::LOOK.to_vec(), size, reach: span * reach, far: span, rays: 8, during: (0.8, 0.91) })?;
    s.progress(0.92, "Painting from the pictures")?;
    // compare with the colours it has now
    let shape = Shape { pos: target.mesh.positions.to_vec(), tri: target.mesh.indices.to_vec(), color: colors_by_nearest(doc, source, &target.mesh) };
    let mut seen = vec![];
    for i in inputs {
        let l = likeness::fit_near(&shape, &i.prepared.picture, i.azimuth(turn, &seen));
        seen.push(Some(l.ok_or_else(|| Error::invalid("a picture could not be matched to the object; say from where it shows it: {\"path\": \"...\", \"angle\": \"front\"}"))?));
    }
    let mut seen: Vec<Likeness> = seen.into_iter().flatten().collect();
    for (k, l) in seen.iter().enumerate().filter(|(_, l)| l.overlap < 0.75) {
        s.note(format!("picture {} and the object have different outlines (overlap {:.0}%), so things may sit in the wrong place; use a picture of this very shape, taken from the \"angle\" you give", k + 1, l.overlap * 100.0));
    }
    let mut baked = baked;
    let mut done = paint::Painted::default();
    let mut painted = 0.0;
    if let Some((_, colors)) = baked.maps.iter_mut().find(|m| m.0 == Map::Color) {
        let layout = Layout::new(&target.mesh, colors.width());
        if settle && seen[0].overlap > 0.5 {
            paint::settle(colors, &target.mesh, &inputs[0].prepared.picture, &seen[0].eye);
        }
        for (k, (i, l)) in inputs.iter().zip(&seen).enumerate().filter(|(_, (_, l))| l.overlap > 0.5) {
            paint::project(colors, &target.mesh, &layout, &i.prepared.picture, &l.eye, i.keep(k), i.counts(k), &mut done);
        }
        painted = done.share(&layout);
        for (l, i) in seen.iter_mut().zip(inputs) {
            *l = paint::judge(colors, &target.mesh, &i.prepared.picture, &l.eye);
        }
    }
    let (material, images) = remake::dress(s, object, baked)?;
    s.sub("material.assign", json!({ "objects": object, "material": material }))?;
    let picture = contact(s, object, inputs, &seen[0], 0.0)?;
    Ok(json!({ "object": object, "material": material, "images": images, "from_picture": super::num(painted), "likeness": report(&seen[0]), "picture": picture }))
}
fn colors_by_nearest(doc: &Doc, source: &Look, m: &RenderMesh) -> Vec<Vec3> {
    let colors = remake::look_colors(doc, source);
    let o = genga_geo::bake::Origin::new(&source.mesh);
    let far = source.mesh.bounds.size().length().max(m.bounds.size().length());
    m.indices
        .par_iter()
        .map(|t| {
            let [a, b, c] = t.map(|v| m.positions[v as usize]);
            o.at((a + b + c) / 3.0, (b - a).cross(c - a).normalize_or(Vec3::Z), far).map_or(Vec3::splat(0.5), |f| colors[f.tri as usize])
        })
        .collect()
}
fn mesh_target(s: &Session, object: Option<&str>) -> Result<String> {
    let n = s.target(object)?;
    match &s.doc.object(&n)?.data {
        ObjectData::Mesh(_) if s.doc.mesh_of(&n)?.face_count() > 0 => Ok(n),
        d => Err(Error::invalid(format!("\"{n}\" is a {} object without faces; pass \"object\" with a mesh object (object.convert makes a mesh from curves and texts)", d.type_name()))),
    }
}
fn texture_size(v: Option<u32>) -> Result<u32> {
    let v = v.unwrap_or(2048);
    if (256..=8192).contains(&v) { Ok(v) } else { Err(Error::invalid(format!("\"texture\" is {v}; use 256 to 8192 pixels, for example 2048"))) }
}

/// New colours and surface for a model that exists, from a picture that shows how it should look. The
/// shape stays. What the picture does not show is made up to match. Two to four minutes.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Texture {
    object: Option<String>,
    /// picture of a thing with about the same shape
    image: Picture,
    #[serde(default)]
    quality: QualityP,
    /// pixels per side (default 2048)
    texture: Option<u32>,
    seed: Option<u64>,
    /// a raw model from an earlier answer: takes its colours without generating again
    raw: Option<String>,
}
fn texture(s: &mut Session, p: Texture) -> Result<Value> {
    let object = mesh_target(s, p.object.as_deref())?;
    let size = texture_size(p.texture)?;
    let inputs = inputs(s, None, std::slice::from_ref(&p.image), 0.04)?;
    let raw = match &p.raw {
        Some(r) => s.doc.resolve_path(r),
        None => generate(s, &inputs[0].prepared.picture, p.quality.into(), p.seed.unwrap_or(1), &object, 0.04, 0.72)?.0,
    };
    let made = read_raw(&raw)?;
    s.progress(0.74, "Laying the new surface over the old shape")?;
    let own = remake::look_of(s, std::slice::from_ref(&object))?;
    let to = lay_over(&made.look.mesh, &own.mesh);
    if to.1 > 0.08 {
        s.note(format!("the shape in the picture and the object differ ({:.0}% of the size on average), so colours may sit in the wrong places", to.1 * 100.0));
    }
    let mut source = Look::default();
    source.add(&made.look.mesh, to.0, made.look.materials.iter().cloned());
    let mut r = repaint(s, &object, &made.doc, &source, &inputs, size, 0.12, true)?;
    r["raw"] = json!(raw);
    Ok(r)
}
/// Turn and stretch a model until it lies on another one. Also how far apart they are on average, as part
/// of the size.
fn lay_over(m: &RenderMesh, on: &RenderMesh) -> (Affine3A, f32) {
    let shape = Mesh { positions: on.positions.clone(), face_offsets: (0..=on.indices.len() as u32).map(|i| i * 3).collect::<Vec<_>>().into(), corner_verts: on.indices.iter().flatten().copied().collect::<Vec<_>>().into(), ..Default::default() };
    let tree = MeshBvh::new(&shape);
    let step = (m.positions.len() / 1500).max(1);
    let pts: Vec<Vec3> = m.positions.iter().step_by(step).copied().collect();
    let size = on.bounds.size().length().max(1e-9);
    (0..24)
        .into_par_iter()
        .map(|i| {
            let turn = Affine3A::from_rotation_z(i as f32 * std::f32::consts::TAU / 24.0);
            let b = Aabb::from_points(&m.positions.iter().step_by(3).map(|p| turn.transform_point3(*p)).collect::<Vec<_>>());
            let k = on.bounds.size() / b.size().max(Vec3::splat(1e-9));
            // not more stretching than two similar things need
            let even = (k.x * k.y * k.z).cbrt();
            let k = k.clamp(Vec3::splat(even * 0.7), Vec3::splat(even * 1.45));
            let a = Affine3A::from_translation(on.bounds.center()) * Affine3A::from_scale(k) * Affine3A::from_translation(-b.center()) * turn;
            let far = pts.iter().map(|p| tree.nearest(a.transform_point3(*p), size).map_or(size, |h| h.distance)).sum::<f32>() / pts.len().max(1) as f32 / size;
            // a cube fits in four ways: the least turned one is meant
            (a, far + if i == 0 { 0.0 } else { 0.004 })
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
}

/// Bring a model closer to pictures: the details they show (faces, letters, patterns, other sides) are
/// painted into its textures from the camera that fits. The shape stays; for another shape make a new
/// one with gen.model. Seconds, and needs no generator when the pictures have a transparent background.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Refine {
    object: Option<String>,
    image: Option<Picture>,
    /// [{"path": "back.png", "angle": "back"}, {"path": "left.png", "angle": "left"}]
    #[serde(default)]
    images: Vec<Picture>,
    /// pixels per side (default 2048)
    texture: Option<u32>,
}
fn refine(s: &mut Session, p: Refine) -> Result<Value> {
    let object = mesh_target(s, p.object.as_deref())?;
    let size = texture_size(p.texture)?;
    let all: Vec<Picture> = p.image.into_iter().chain(p.images).collect();
    if all.is_empty() {
        return Err(Error::invalid("give pictures of the model: \"images\": [{\"path\": \"back.png\", \"angle\": \"back\"}]"));
    }
    let mut list = vec![];
    for (k, a) in all.iter().enumerate() {
        list.extend(inputs(s, None, std::slice::from_ref(a), 0.0).map_err(|e| Error::invalid(format!("picture {}: {e}", k + 1)))?);
    }
    let doc = s.doc.clone();
    let source = remake::look_of(s, std::slice::from_ref(&object))?;
    repaint(s, &object, &doc, &source, &list, size, 0.02, false)
}

// ---------------------------------------------------------------- blockouts and scenes

/// Turn a rough blockout of boxes and cylinders into a detailed model: it is photographed, made into a
/// real picture by your words (needs gen.setup {"for": "words"}), and that becomes the model, at the
/// place and in the size of the blockout, which is hidden.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FromScene {
    /// collection with the blockout
    collection: Option<String>,
    /// or its objects
    objects: Option<Names>,
    /// what it should become: "an old wooden windmill with a stone base". Without it the blockout itself is copied, softer but not more detailed
    prompt: Option<String>,
    /// how freely the words may change the blockout: 0.4 close to it, 0.9 free (default 0.65)
    strength: Option<f32>,
    name: Option<String>,
    #[serde(default)]
    quality: QualityP,
    faces: Option<usize>,
    seed: Option<u64>,
    #[serde(default)]
    style: Style,
    /// camera to photograph it from: degrees around it, 0 = front (default 35)
    angle: Option<f32>,
}
fn from_scene(s: &mut Session, p: FromScene) -> Result<Value> {
    let objects: Vec<String> = match (&p.collection, &p.objects) {
        (Some(c), _) => s.doc.collection(c)?.objects.clone(),
        (None, o) => s.targets(o.as_ref())?,
    };
    let objects: Vec<String> = objects.iter().flat_map(|n| s.doc.with_descendants(n)).collect();
    let look = remake::look_of(s, &objects)?;
    if look.mesh.indices.is_empty() {
        return Err(Error::invalid("the blockout has no surface; build it from simple shapes first, for example object.add {\"type\": \"cube\", \"size\": [2, 2, 3]}"));
    }
    let strength = p.strength.unwrap_or(0.65);
    if !(0.05..=1.0).contains(&strength) {
        return Err(Error::invalid(format!("\"strength\" is {strength}; use 0.05 to 1, for example 0.65")));
    }
    let around = p.angle.unwrap_or(35.0).to_radians();
    let from = vec3(around.sin(), -around.cos(), 0.35);
    let doc = s.doc.clone();
    s.progress(0.01, "Photographing the blockout")?;
    let mut picture = shot(s, &doc, &Shot { width: 1024, height: 1024, samples: 48, focus: objects.clone(), from });
    let name = p.name.clone().or(p.collection.clone()).unwrap_or_else(|| "Model".into());
    let mut start = 0.04;
    if let Some(words) = &p.prompt {
        free_card(s);
        let a = save(&picture, "blockout")?;
        let prompt = format!("{words}, a single complete object, whole object in frame, plain light grey background, soft even light");
        let made = engine::pictures(&Words { prompt: &prompt, width: 1024, height: 1024, seed: p.seed.unwrap_or(1), from: Some((&a, strength)), mask: None, count: 1 }, &std::env::temp_dir().join("genga"), &mut |f, w| s.progress(0.04 + 0.16 * f, w).is_ok());
        _ = std::fs::remove_file(&a);
        picture = take(&made?.0)?;
        start = 0.2;
    } else {
        s.note("without \"prompt\" the model is a softer copy of the blockout; say what it should become to get details");
    }
    let shown = save(&picture, "detailed")?;
    let path = shown.to_string_lossy().to_string();
    let m = Model { image: Some(path), images: vec![], name: Some(name), quality: p.quality, faces: p.faces, texture: None, height: Some(1.0), seed: p.seed, location: Some(Xyz(Vec3::ZERO)), style: p.style, symmetric: true, quads: true, keep_raw: false, raw: None, sheet: false };
    let o = finish_of(s, &m)?;
    let inputs = inputs(s, m.image.as_ref(), &[], start + 0.02)?;
    let (raw, _) = generate(s, &inputs[0].prepared.picture, p.quality.into(), p.seed.unwrap_or(1), &o.name, start + 0.02, 0.86)?;
    let f = finish(s, read_raw(&raw)?, &inputs, &o, 0.86)?;
    // the picture was taken from a known side of the blockout, so the model turns with it
    let q = std::f32::consts::FRAC_PI_2;
    let turn = ((around - f.likeness.eye.azimuth) / q).round() * q;
    let m = s.doc.mesh_of_mut(&f.object)?;
    let r = Mat3A::from_rotation_z(turn);
    m.positions = m.positions.iter().map(|p| r * *p).collect::<Vec<_>>().into();
    let (have, want) = (m.bounds(), look.mesh.bounds);
    let k = want.size() / have.size().max(Vec3::splat(1e-6));
    let k = (k.x * k.y * k.z).cbrt();
    let c = have.center();
    m.positions = m.positions.iter().map(|p| (*p - vec3(c.x, c.y, have.min.z)) * k).collect::<Vec<_>>().into();
    let size = have.size() * k;
    s.doc.object_mut(&f.object)?.location = want.center().with_z(want.min.z);
    for n in &objects {
        let o = s.doc.object_mut(n)?;
        (o.hide_viewport, o.hide_render) = (true, true);
    }
    s.sub("object.select", json!({ "objects": f.object }))?;
    let sheet = contact(s, &f.object, &inputs, &f.likeness, turn)?;
    let mut r = f.result;
    r["height"] = super::num(size.z);
    r["size"] = super::xyz(size);
    r["picture"] = json!(sheet);
    r["detailed_picture"] = json!(shown);
    r["raw"] = json!(raw);
    r["hidden"] = json!(objects);
    Ok(r)
}

/// Rebuild a picture with several things as a scene: each thing is cut out, made into a model and put on
/// the ground at the place and size it has in the picture, and a camera looks at it the same way.
///
/// Good for 2 to 6 things that stand apart on a floor or table. Things that touch count as one unless
/// you mark them with `regions`; walls and floor are not built. Each thing takes two to four minutes.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SceneP {
    image: String,
    /// boxes around the things, as parts of the picture from the top left: [[left, top, right, bottom], ...]. Default: found by themselves
    regions: Option<Vec<[f32; 4]>>,
    /// names in the order of the regions, from left to right
    names: Option<Vec<String>>,
    /// at most this many things, the largest first (default 6)
    most: Option<usize>,
    /// metres: the tallest thing; default 1
    height: Option<f32>,
    #[serde(default)]
    quality: QualityP,
    faces: Option<usize>,
    seed: Option<u64>,
    #[serde(default)]
    style: Style,
    /// raw models from an earlier answer, one for each thing: place them again without generating
    raw: Option<Vec<String>>,
}
fn scene(s: &mut Session, p: SceneP) -> Result<Value> {
    let i = load(s, &p.image)?;
    let (w, h) = (i.width() as f32, i.height() as f32);
    let cutout = cut(s, i, 0.0, 0.03)?;
    let most = p.most.unwrap_or(6).clamp(1, 12);
    let mut regions: Vec<[f32; 4]> = match &p.regions {
        Some(r) => {
            for b in r {
                if !(b[0] >= 0.0 && b[1] >= 0.0 && b[2] <= 1.0 && b[3] <= 1.0 && b[0] < b[2] && b[1] < b[3]) {
                    return Err(Error::invalid(format!("the region {b:?} is not [left, top, right, bottom] with numbers from 0 to 1")));
                }
            }
            r.clone()
        }
        None => {
            let found = picture::regions(&cutout);
            let big = found.first().map_or(0.0, |r| r.area);
            let mut l: Vec<[f32; 4]> = found.iter().filter(|r| r.area > big * 0.03 && r.area > 0.002).take(most).map(|r| { let b = r.bounds; let m = 0.004; [b[0] - m, b[1] - m, b[2] + m, b[3] + m].map(|v| v.clamp(0.0, 1.0)) }).collect();
            l.sort_by(|a, b| (a[0] + a[2]).total_cmp(&(b[0] + b[2])));
            if found.len() > most {
                s.note(format!("only the {most} largest of {} things were made", found.len()));
            }
            l
        }
    };
    regions.truncate(12);
    if regions.is_empty() {
        return Err(Error::invalid("nothing stands out from the background; mark the things: \"regions\": [[left, top, right, bottom], ...] with numbers from 0 to 1"));
    }
    if regions.len() == 1 && p.regions.is_none() {
        s.note("only one thing was found. If there are several that touch each other, mark them: \"regions\": [[0.05, 0.3, 0.4, 0.9], [0.4, 0.2, 0.9, 0.9]]");
    }
    let n = regions.len();
    if p.raw.as_ref().is_some_and(|r| r.len() != n) {
        return Err(Error::invalid(format!("\"raw\" needs one model for each of the {n} things")));
    }
    let q: Quality = p.quality.into();
    struct Thing {
        object: String,
        l: Likeness,
        frame: [f32; 3],
        /// metres per unit of the raw model, as made
        height: f32,
        raw: PathBuf,
        size: Vec3,
    }
    let mut things: Vec<Thing> = vec![];
    for (k, b) in regions.iter().enumerate() {
        let (a, z) = (0.03 + 0.9 * k as f32 / n as f32, 0.03 + 0.9 * (k + 1) as f32 / n as f32);
        let prepared = picture::prepare(&cutout, Some(*b)).map_err(|e| Error::invalid(format!("thing {}: {e}", k + 1)))?;
        let name = p.names.as_ref().and_then(|x| x.get(k).cloned()).unwrap_or_else(|| format!("Thing {}", k + 1));
        let raw = match &p.raw {
            Some(r) => s.doc.resolve_path(&r[k]),
            None => generate(s, &prepared.picture, q, p.seed.unwrap_or(1), &name, a, a + (z - a) * 0.88)?.0,
        };
        let made = read_raw(&raw)?;
        let faces = p.faces.unwrap_or(4000);
        let o = Finish { name, faces, texture: 1024, height: Some(1.0), location: Vec3::ZERO, style: p.style, symmetric: true, quads: true, keep_raw: false, sheet: false };
        let tall = made.look.mesh.bounds.size().z;
        let frame = prepared.frame;
        let f = finish(s, made, &[Input { prepared, angle: None, mirror_of: None }], &o, a + (z - a) * 0.9)?;
        let size = s.doc.mesh_of(&f.object)?.bounds().size();
        things.push(Thing { object: f.object, l: f.likeness, frame, height: tall, raw, size });
    }
    // One camera for all: it stands above the ground and looks down by what most things say.
    let mut tilt: Vec<f32> = things.iter().map(|t| t.l.eye.elevation).collect();
    tilt.sort_by(f32::total_cmp);
    let tilt = tilt[tilt.len() / 2].clamp(3f32.to_radians(), 80f32.to_radians());
    let focal = 1.6 * w.max(h);
    let up = vec3(0.0, tilt.sin(), tilt.cos());
    let ahead = vec3(0.0, tilt.cos(), -tilt.sin());
    let eye = Vec3::Z;
    let mut placed = vec![];
    for t in &things {
        // the middle of the thing in the picture, at the height it has above the ground
        let e = &t.l.eye;
        let px = |v: Vec2| vec2(t.frame[0], t.frame[1]) + v * t.frame[2];
        // how many pixels one unit of the raw model is long at the distance of its middle
        let per_unit = e.scale / e.distance() * t.frame[2];
        let mid = px(e.project(e.center).truncate());
        let ray = (ahead * focal + Vec3::X * (mid.x - w * 0.5) - up * (mid.y - h * 0.5)) / focal;
        // the middle lies half its height above the ground: distance d with size = per_unit^-1 * d * focal
        let half = 0.5 * t.height * per_unit / focal;
        let d = eye.z / (half - ray.z).max(1e-3);
        let at = eye + ray * d;
        let scale = t.height * per_unit / focal * d;
        // it is seen a little from the side when it is not in the middle
        let turn = ray.x.atan2(ray.y);
        placed.push((at.with_z(0.0), scale, -e.azimuth - turn, d));
    }
    let tallest = placed.iter().map(|p| p.1).fold(0.0, f32::max).max(1e-6);
    let k = p.height.unwrap_or(1.0) / tallest;
    // the group stands around the middle of the scene
    let c = placed.iter().map(|p| p.0).sum::<Vec3>() / n as f32 * k;
    let home = s.doc.scene.cursor_location;
    let mut out = vec![];
    for (t, (at, tall, turn, _)) in things.iter().zip(&placed) {
        let m = s.doc.mesh_of_mut(&t.object)?;
        let size = tall * k;
        m.positions = m.positions.iter().map(|p| *p * size).collect::<Vec<_>>().into();
        let o = s.doc.object_mut(&t.object)?;
        o.location = home + *at * k - c;
        o.rotation_euler.z = *turn;
        out.push(json!({ "object": t.object, "location": super::xyz(home + *at * k - c), "size": super::xyz(t.size * size), "likeness": report(&t.l), "raw": t.raw }));
    }
    let far = placed.iter().map(|p| p.3).sum::<f32>() / n as f32;
    let camera = s.sub("camera.add", json!({ "name": "Picture camera" }))?["objects"][0]["name"].as_str().unwrap_or("Picture camera").to_string();
    {
        let place = Affine3A::from_mat3_translation(genga_core::glam::Mat3::from_cols(Vec3::X, up, -ahead), home + eye * k - c);
        s.set_matrix_world(&camera, place)?;
        let ObjectData::Camera(data) = s.doc.object(&camera)?.data.clone() else { return Err(Error::other("no camera")) };
        let lens = s.doc.camera_mut(&data)?;
        // the sensor spans the longer side
        lens.lens = lens.sensor_width * 1.6;
        lens.dof.focus_distance = far * k;
    }
    s.progress(0.95, "Taking a picture")?;
    let mut doc = s.doc.clone();
    doc.scene_mut().camera = Some(camera.clone());
    let side = 640.0 / w.max(h);
    let (pw, ph) = (((w * side) as u32).max(2), ((h * side) as u32).max(2));
    let mut only = doc.clone();
    let keep: Vec<String> = things.iter().map(|t| t.object.clone()).chain([camera.clone()]).collect();
    for n in doc.objects.keys().filter(|n| !keep.contains(n)) {
        only.object_mut(n)?.hide_render = true;
    }
    let now = shot(s, &only, &Shot { width: pw, height: ph, samples: 48, focus: vec![], from: Vec3::ZERO });
    let before = image::imageops::resize(&load(s, &p.image)?, pw, ph, image::imageops::FilterType::Triangle);
    let picture = store(&sheet(&[("picture".into(), before), ("scene".into(), now)], 2), None, "scene")?;
    s.sub("object.select", json!({ "objects": things.iter().map(|t| t.object.clone()).collect::<Vec<_>>() }))?;
    if p.height.is_none() {
        s.note("the picture does not tell the real size, so the tallest thing is 1 m high; pass \"height\" in metres");
    }
    Ok(json!({ "objects": out, "camera": camera, "picture": picture, "limits": "things that touch, stand behind each other or hang in the air need a hand: move them with object.transform" }))
}

// ---------------------------------------------------------------- words

/// Create a picture from words, on this computer, for gen.model or as a texture or backdrop. About 30 seconds.
///
/// For a model, describe one thing: material, colour, style and view ("three quarter view"), and leave
/// `for_model` on: it adds a plain background and the whole object in the frame.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WordsP {
    prompt: String,
    /// ask for one whole object on a plain background
    #[serde(default = "yes")]
    for_model: bool,
    /// where to write the PNG; default: a new file in the temporary folder
    path: Option<String>,
    /// pixels, 256 to 1536 (default 1024)
    width: Option<u32>,
    height: Option<u32>,
    /// another number gives another picture
    seed: Option<u64>,
    /// start from this picture and change it
    image: Option<String>,
    /// with `image`: 0.3 keeps most of it, 0.9 hardly anything (default 0.6)
    strength: Option<f32>,
}
fn words(s: &mut Session, p: WordsP) -> Result<Value> {
    if p.prompt.trim().is_empty() {
        return Err(Error::invalid("\"prompt\" is empty; describe the picture, for example \"a red wooden toy train, three quarter view\""));
    }
    let side = |v: Option<u32>, what: &str| match v.unwrap_or(1024) {
        v @ 256..=1536 => Ok(v / 16 * 16),
        v => Err(Error::invalid(format!("\"{what}\" is {v}; use 256 to 1536 pixels"))),
    };
    let (w, h) = (side(p.width, "width")?, side(p.height, "height")?);
    let strength = p.strength.unwrap_or(0.6);
    let start = match &p.image {
        Some(i) => Some(save(&image::imageops::resize(&load(s, i)?, w, h, image::imageops::FilterType::Triangle), "start")?),
        None => None,
    };
    let prompt = if p.for_model { format!("{}, a single complete object, whole object in frame with some space around it, plain light grey background, soft even light", p.prompt.trim().trim_end_matches('.')) } else { p.prompt.clone() };
    free_card(s);
    let made = engine::pictures(&Words { prompt: &prompt, width: w, height: h, seed: p.seed.unwrap_or(1), from: start.as_deref().map(|i| (i, strength)), mask: None, count: 1 }, &std::env::temp_dir().join("genga"), &mut |f, w| s.progress(f, w).is_ok());
    if let Some(i) = start {
        _ = std::fs::remove_file(i);
    }
    let (files, cost) = made?;
    let to = store(&take(&files)?, p.path.map(|f| s.doc.resolve_path(&f).to_string_lossy().into_owned()).as_deref(), "words")?;
    let mut r = json!({ "picture": to, "seconds": cost.seconds.round(), "graphics_memory_mb": cost.memory });
    if p.for_model {
        r["next"] = json!(format!("look at the picture; when it is right: gen.model {{\"image\": \"{}\"}}", to.display()));
    }
    Ok(r)
}

#[cfg(test)]
pub(super) mod tests;
