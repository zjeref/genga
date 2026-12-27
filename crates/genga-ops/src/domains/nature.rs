//! Trees and plants that grow from a few numbers (the growing itself is in genga-nature).

use super::{num, object::{Placement, place_new}, xyz};
use crate::*;
use genga_core::*;
use genga_nature::{Crown, Pictures, Season, Style, Tree, Wish};
use schemars::JsonSchema;
use serde::Deserialize;
use std::path::Path;

pub(crate) fn register(r: &mut Registry) {
    r.op("nature.tree", tree);
    r.op("nature.plant", plant);
    r.op("nature.rock", rock);
    r.op("nature.ground", ground);
    r.op("nature.set", set);
    r.op("nature.export", export);
}

/// Did it grow here? Then its roots belong into the ground.
pub(crate) fn grew(o: &Object) -> bool { o.props.contains_key(WISH) || o.props.contains_key(GROUND) }
/// What an object that grew here remembers: export grows it once more, with all its steps of detail.
pub(crate) const WISH: &str = "nature";
/// What a rock remembers: the call that makes it again.
pub(crate) const ROCK: &str = "nature_rock";

/// A tree for games: trunk and branches as one closed mesh, leaves as cards from one picture, three steps of detail, wind. The same `seed` always gives the same tree.
///
/// `{"kind": "oak", "seed": 3}`. Write it for Godot with asset.export: near, middle and far step, moving leaves, a trunk to bump into.
#[derive(Deserialize, JsonSchema)]
struct MakeTree {
    /// oak (default), birch, pine, spruce, willow, palm, dead, sapling
    kind: Option<String>,
    /// another number, another tree of the same kind (default 1)
    seed: Option<u64>,
    /// metres; default: what is usual for its kind and age
    height: Option<f32>,
    /// 0 young, 0.5 grown up (default), 1 very old
    age: Option<f32>,
    /// spring, summer (default), autumn or winter (without leaves, unless it keeps them)
    #[serde(default)]
    season: Season,
    /// normal (default), wide, narrow or sparse
    #[serde(default)]
    crown: Crown,
    /// 0 upright (default), 1 bent by the wind of many years
    #[serde(default)]
    bend: f32,
    /// natural (default) or low_poly
    #[serde(default)]
    style: Style,
    /// snow on what looks to the sky
    #[serde(default)]
    snow: bool,
    /// of the leaves; default: as they are in nature
    color: Option<Color>,
    /// size of one of the 8 cells of the leaf picture (default 512); the bark gets twice that
    texture: Option<usize>,
    #[serde(flatten)]
    place: Placement,
}
fn hex(c: Color) -> String {
    let [r, g, b] = genga_core::color::linear_to_srgb8(c.rgb());
    format!("#{r:02x}{g:02x}{b:02x}")
}
fn tree(s: &mut Session, p: MakeTree) -> Result<Value> {
    if p.place.scale.is_some() { return Err(Error::invalid("a tree has no `scale`: say its `height` in metres, then leaves and bark keep their size")) }
    let kind = p.kind.unwrap_or_else(|| "oak".into());
    if !trees().contains(&kind.as_str()) { return Err(Error::not_found("kind of tree", &kind, trees())) }
    let wish = Wish { kind, seed: p.seed.unwrap_or(1), height: p.height, age: p.age.unwrap_or(0.5), season: p.season, crown: p.crown, bend: p.bend, style: p.style, snow: p.snow, color: p.color.map(hex), pixels: p.texture.unwrap_or(512), ..Default::default() };
    grow(s, wish, &p.place)
}
/// What nature.tree makes; the bush grows the same way but is a plant.
fn trees() -> Vec<&'static str> {
    genga_nature::kinds().into_iter().filter(|k| *k != "bush").collect()
}

/// A small plant for games: bush, fern, grass, flowers... A few cards from one picture, three steps of detail, wind, nothing to bump into.
///
/// `{"kind": "daisy", "seed": 2}`. asset.export also writes a patch of 10 x 10 m full of it as one MultiMesh.
#[derive(Deserialize, JsonSchema)]
struct MakePlant {
    /// grass (default), tall_grass, fern, bush, reeds, daisy, poppy, cornflower (or flowers: one of the three), ivy (climbs a wall behind it), mushroom, wheat (or crops), corn
    kind: Option<String>,
    /// another number, another plant of the same kind (default 1)
    seed: Option<u64>,
    /// metres; default: what is usual for its kind
    height: Option<f32>,
    /// of its flower or its cap; of the leaves of a bush
    color: Option<Color>,
    /// a bush stops who runs into it (default: one walks through it); worth it above 1.5 m
    #[serde(default)]
    collision: bool,
    /// size of one of the 8 cells of the picture (default 256)
    texture: Option<usize>,
    #[serde(flatten)]
    place: Placement,
}
fn plant(s: &mut Session, p: MakePlant) -> Result<Value> {
    if p.place.scale.is_some() { return Err(Error::invalid("a plant has no `scale`: say its `height` in metres")) }
    let seed = p.seed.unwrap_or(1);
    let kind = match p.kind.as_deref().unwrap_or("grass") {
        "flowers" | "flower" => ["daisy", "poppy", "cornflower"][seed as usize % 3].to_string(),
        "crops" => "wheat".into(),
        "mushrooms" => "mushroom".into(),
        k => k.to_string(),
    };
    let all: Vec<&str> = genga_nature::plants().into_iter().chain(["bush"]).collect();
    if !all.contains(&kind.as_str()) { return Err(Error::not_found("plant", &kind, all)) }
    if p.collision && kind != "bush" { return Err(Error::invalid(format!("one walks through {kind}: only a bush has `collision`"))) }
    grow(s, Wish { kind, seed, height: p.height, color: p.color.map(hex), collision: p.collision, pixels: p.texture.unwrap_or(256), ..Default::default() }, &p.place)
}
fn grow(s: &mut Session, wish: Wish, place: &Placement) -> Result<Value> {
    if !wish.pixels.is_power_of_two() || !(64..=2048).contains(&wish.pixels) { return Err(Error::invalid(format!("`texture` is 64, 128, 256, 512, 1024 or 2048, not {}", wish.pixels))) }
    s.progress(0.1, "Growing")?;
    let (t, pictures) = genga_nature::make(&wish)?;
    let materials = looks(s, &wish, &t, &pictures)?;
    let mesh = s.doc.add_mesh(&wish.kind, mesh(&t, &materials)?);
    let name = place_new(s, ObjectData::Mesh(mesh), &wish.kind, place)?;
    let o = s.doc.object_mut(&name)?;
    o.props.insert(WISH.into(), serde_json::to_value(&wish)?);
    o.props.insert("asset_kind".into(), json!("plant"));
    let size = { let mut b = Aabb::EMPTY; t.wood.points.iter().chain(&t.leaves.points).for_each(|q| b.add(*q)); b.size() };
    Ok(json!({
        "object": name, "kind": wish.kind, "seed": wish.seed, "height": num(t.height), "size": xyz(size), "trunk_radius": t.trunk.map(|t| num(t.0)),
        "triangles": weights(&t), "materials": materials,
        "next": "asset.export writes it for Godot with all three steps of detail and wind; nature.export writes everything that grew here together",
    }))
}
fn weights(t: &Tree) -> Value {
    let count = |f: fn(&genga_nature::Part) -> usize| f(&t.wood) + f(&t.leaves);
    json!({ "near": count(|p| p.near.len()), "middle": count(|p| p.middle.len()), "far": count(|p| p.far.len()) })
}
/// The near step as one mesh: the closed wood, then the cards.
fn mesh(t: &Tree, materials: &[String]) -> Result<Mesh> {
    let (points, wood) = &t.closed;
    let n = points.len() as u32;
    let mut positions = points.clone();
    let mut colors = vec![[0.0; 4]; points.len()];
    for (a, b) in wood.iter().zip(&t.wood.near) { for j in 0..3 { colors[a[j] as usize] = t.wood.colors[b[j] as usize] } }
    // of the leaves only the points of this step
    let last = t.leaves.near.iter().flatten().max().map_or(0, |i| *i as usize + 1);
    positions.extend(&t.leaves.points[..last]);
    colors.extend(&t.leaves.colors[..last]);
    let faces: Vec<[u32; 3]> = wood.iter().copied().chain(t.leaves.near.iter().map(|f| f.map(|i| i + n))).collect();
    let mut m = Mesh::from_polygons(positions, &faces, &[])?;
    let corners = || t.wood.near.iter().map(|f| (&t.wood, f)).chain(t.leaves.near.iter().map(|f| (&t.leaves, f)));
    m.uv_maps = vec![UvMap { name: "UVMap".into(), data: corners().flat_map(|(p, f)| f.map(|i| p.uvs[i as usize])).collect::<Vec<_>>().into() }];
    m.corner_normals = corners().flat_map(|(p, f)| f.map(|i| p.normals[i as usize])).collect::<Vec<_>>().into();
    m.colors = vec![ColorAttribute { name: "Wind".into(), domain: Domain::Point, data: colors.into() }];
    m.face_smooth = vec![1; faces.len()].into();
    // a plant without wood has only one material
    m.face_material = (0..faces.len()).map(|i| (i >= wood.len() && materials.len() > 1) as u32).collect::<Vec<_>>().into();
    m.materials = materials.iter().map(|n| Some(n.clone())).collect();
    m.validate()?;
    Ok(m)
}
/// Bark and leaves as materials with their pictures inside the document. Trees with the same bark share it.
fn looks(s: &mut Session, w: &Wish, t: &Tree, p: &Pictures) -> Result<Vec<String>> {
    let image = |s: &mut Session, name: String, data: Vec<u8>, flat: bool| -> String {
        let same = s.doc.images.iter().find(|(n, i)| n.starts_with(&name) && i.packed[..] == data[..]).map(|i| i.0.clone());
        same.unwrap_or_else(|| s.doc.add_image(&name, Image { packed: data.into(), colorspace: if flat { ColorSpace::NonColor } else { ColorSpace::Srgb }, ..Default::default() }))
    };
    let mut out = vec![];
    let mut parts = vec![];
    if !t.wood.near.is_empty() { parts.push(("bark", vec![("color", &p.bark, false), ("normal", &p.bark, true)])) }
    if let Some(l) = &p.leaves { parts.push(("leaves", vec![("color", l, false), ("normal", l, true)])) }
    for (what, pictures) in parts {
        let names: Vec<String> = pictures.into_iter().map(|(k, q, flat)| image(s, format!("{} {what} {k}", w.kind), if flat { q.normal_png() } else { q.color_png() }, flat)).collect();
        let (color, normal) = (names[0].clone(), names[1].clone());
        let name = format!("{} {what}", w.kind);
        // the same pictures, the same material
        let there = s.doc.materials.iter().find(|(n, m)| n.starts_with(&name) && m.node_tree.nodes.values().any(|n| n.props.get("image").is_some_and(|i| i == &color))).map(|m| m.0.clone());
        if let Some(n) = there { out.push(n); continue }
        let m = s.sub("material.add", json!({ "name": name, "color": "#808080", "metallic": 0.0, "roughness": if what == "bark" { 0.9 } else { 0.78 } }))?;
        let m = m["name"].as_str().unwrap_or(&name).to_string();
        let mut maps = json!({ "color": color, "normal": normal });
        if what == "leaves" { maps["alpha"] = json!(color) }
        s.sub("material.texture", json!({ "material": m, "maps": maps }))?;
        if what == "leaves" { let_light_through(&mut s.doc.material_mut(&m)?.node_tree, &color)? }
        out.push(m);
    }
    Ok(out)
}
/// A leaf in front of the sun glows: part of its light comes from behind. Holes in the picture stay holes.
fn let_light_through(t: &mut NodeTree, color: &str) -> Result<()> {
    let main = t.main_shader().ok_or_else(|| Error::other("the material has no shader"))?;
    let picture = t.nodes.iter().find(|(_, n)| n.props.get("image").is_some_and(|i| i == color)).map(|n| n.0.clone()).ok_or_else(|| Error::other("the material has no picture"))?;
    let out = t.nodes.iter().find(|(_, n)| n.kind == "ShaderNodeOutputMaterial").map(|n| n.0.clone()).ok_or_else(|| Error::other("the material has no output"))?;
    let back = t.add(Node::new("ShaderNodeBsdfTranslucent")?);
    t.link(&picture, "Color", &back, "Color")?;
    let mut part = Node::new("ShaderNodeMath")?;
    part.set_prop("operation", &json!("MULTIPLY"))?;
    part.set_input("Value_001", &json!(0.35))?;
    let part = t.add(part);
    t.link(&picture, "Alpha", &part, "Value")?;
    let mix = t.add(Node::new("ShaderNodeMixShader")?);
    t.link(&part, "Value", &mix, "Fac")?;
    t.link(&main, "BSDF", &mix, "Shader")?;
    t.link(&back, "BSDF", &mix, "Shader_001")?;
    t.link(&mix, "Shader", &out, "Surface")?;
    t.arrange();
    Ok(())
}

/// What a piece of ground remembers.
pub(crate) const GROUND: &str = "nature_ground";

/// Ground that repeats without a seam, as a flat piece with a finished material: colour, relief, light in the gaps and roughness.
///
/// `{"kind": "forest_floor", "size": 10}`. The material goes on anything else too (material.assign); one unit of the UVs is one picture.
#[derive(Deserialize, JsonSchema)]
struct MakeGround {
    /// grass (default), forest_floor, dirt (a path), mud, sand, snow, gravel, cliff
    kind: Option<String>,
    /// another number, another piece of the same ground (default 1)
    seed: Option<u64>,
    /// metres, one side of the piece (default 10)
    size: Option<f32>,
    /// pixels per side (default 1024); one picture covers 1.2 to 4 metres, by its kind
    texture: Option<usize>,
    /// main colour instead of the usual one
    color: Option<Color>,
    #[serde(flatten)]
    place: Placement,
}
fn ground(s: &mut Session, p: MakeGround) -> Result<Value> {
    if p.place.scale.is_some() { return Err(Error::invalid("ground has no `scale`: say its `size` in metres, then its picture keeps its size")) }
    let kind = p.kind.as_deref().unwrap_or("grass").replace([' ', '-'], "_");
    let kind = match kind.as_str() { "dirt_path" | "path" => "dirt".to_string(), "forest" => "forest_floor".into(), k => k.to_string() };
    let (size, pixels, seed) = (p.size.unwrap_or(10.0), p.texture.unwrap_or(1024), p.seed.unwrap_or(1));
    if !(0.1..=1000.0).contains(&size) { return Err(Error::invalid(format!("`size` is in metres, 0.1 to 1000, not {size}"))) }
    if !pixels.is_power_of_two() || !(64..=4096).contains(&pixels) { return Err(Error::invalid(format!("`texture` is 256, 512, 1024, 2048 or 4096, not {pixels}"))) }
    s.progress(0.1, "Laying it out")?;
    let own = p.color.map(hex);
    let g = genga_nature::ground(&kind, seed, pixels, own.as_deref())?;
    let (h, u) = (size / 2.0, size / g.wide);
    let mut m = Mesh::from_polygons(vec![vec3(-h, -h, 0.0), vec3(h, -h, 0.0), vec3(h, h, 0.0), vec3(-h, h, 0.0)], &[[0, 1, 2, 3]], &[])?;
    m.uv_maps = vec![UvMap { name: "UVMap".into(), data: vec![vec2(0.0, 0.0), vec2(u, 0.0), vec2(u, u), vec2(0.0, u)].into() }];
    let mut names = vec![];
    for (what, data, flat) in [("color", g.picture.color_png(), false), ("normal", g.picture.normal_png(), true), ("roughness", g.roughness_png(), true)] {
        names.push(s.doc.add_image(&format!("{kind} {what}"), Image { packed: data.into(), colorspace: if flat { ColorSpace::NonColor } else { ColorSpace::Srgb }, ..Default::default() }));
    }
    let made = s.sub("material.add", json!({ "name": kind, "color": "#808080", "metallic": 0.0, "roughness": 0.9 }))?;
    let material = made["name"].as_str().unwrap_or(&kind).to_string();
    s.sub("material.texture", json!({ "material": material, "maps": { "color": names[0], "normal": names[1], "roughness": names[2] } }))?;
    m.materials = vec![Some(material.clone())];
    m.validate()?;
    let mesh = s.doc.add_mesh(&kind, m);
    let name = place_new(s, ObjectData::Mesh(mesh), &kind, &p.place)?;
    s.doc.object_mut(&name)?.props.insert(GROUND.into(), json!({ "kind": kind, "seed": seed, "size": size, "texture": pixels, "color": own }));
    Ok(json!({ "object": name, "kind": kind, "material": material, "size": num(size), "picture_covers": num(g.wide), "texture": pixels, "next": "asset.export or nature.export writes it for Godot: a material that repeats and a flat piece with collision" }))
}

/// Writes one grown object for Godot into `folder`; the names of its files, its `triangles` and its `collision`. None: it did not grow here.
pub(crate) fn write(o: &Object, folder: &Path, name: &str) -> Result<Option<(Vec<String>, Value)>> {
    if let Some(g) = o.props.get(GROUND) {
        let g: MakeGround = serde_json::from_value(g.clone()).map_err(|e| Error::invalid(format!("the property \"{GROUND}\" of this object: {e}")))?;
        let made = genga_nature::ground(g.kind.as_deref().unwrap_or("grass"), g.seed.unwrap_or(1), g.texture.unwrap_or(1024), g.color.map(hex).as_deref())?;
        return Ok(Some((genga_nature::godot::ground(folder, name, &made, g.size.unwrap_or(10.0))?, json!({ "triangles": { "near": 2 }, "collision": "a box below it" }))));
    }
    let Some(w) = o.props.get(WISH) else { return Ok(None) };
    let wish: Wish = serde_json::from_value(w.clone()).map_err(|e| Error::invalid(format!("the property \"{WISH}\" of this object: {e}")))?;
    let (t, p) = genga_nature::make(&wish)?;
    let mut files = genga_nature::godot::write(folder, name, &t, &p)?;
    if t.wood.near.is_empty() && wish.kind != "ivy" { files.push(genga_nature::godot::patch(folder, name, &t, 10.0, None, wish.seed)?) }
    let stops = if wish.collision { "a cylinder in its middle" } else if t.trunk.is_some() { "a cylinder around the trunk" } else { "none: one walks through it" };
    Ok(Some((files, json!({ "triangles": weights(&t), "collision": stops }))))
}

/// A rock for games, one finished asset with baked textures: boulder, slab, pebbles, cliff, stalagmite or crystal. Its underside is flat and lies a little below the ground.
///
/// `{"kind": "boulder", "size": 1.5, "moss": 0.6}`. For more settings run the recipe "Rocks" and asset.finish yourself.
#[derive(Deserialize, JsonSchema)]
struct MakeRock {
    /// boulder (default), slab, pebbles, cliff (4 of them side by side make a wall), stalagmite (turned upside down it hangs), crystal
    kind: Option<String>,
    /// another number, another rock (default 1)
    seed: Option<u32>,
    /// metres, its widest side; of a stalagmite and a crystal the height. Default: usual for the kind
    size: Option<f32>,
    /// 0 to 1 (default 0.3)
    moss: Option<f32>,
    /// 0 to 1 (default 0)
    snow: Option<f32>,
    /// of the stone
    color: Option<Color>,
    /// of a crystal
    glow: Option<Color>,
    /// most triangles; default: 300 to 1200, by its kind
    faces: Option<usize>,
    /// pixels per side (default 512)
    texture: Option<u32>,
    #[serde(flatten)]
    place: Placement,
}
fn rock(s: &mut Session, p: MakeRock) -> Result<Value> {
    if p.place.scale.is_some() { return Err(Error::invalid("a rock has no `scale`: say its `size` in metres, then its texture stays sharp")) }
    const KINDS: [(&str, f32, usize); 6] = [("boulder", 1.2, 600), ("slab", 1.6, 600), ("pebbles", 0.8, 500), ("cliff", 4.0, 1200), ("stalagmite", 1.6, 700), ("crystal", 0.9, 400)];
    let kind = p.kind.as_deref().unwrap_or("boulder");
    let Some((kind, size, faces)) = KINDS.iter().find(|k| k.0 == kind) else { return Err(Error::not_found("kind of rock", kind, KINDS.map(|k| k.0))) };
    s.progress(0.05, "Shaping")?;
    let mut inputs = json!({ "kind": kind, "seed": p.seed.unwrap_or(1), "size": p.size.unwrap_or(*size), "moss": p.moss.unwrap_or(0.3), "snow": p.snow.unwrap_or(0.0) });
    if let Some(c) = p.color { inputs["color"] = json!(hex(c)) }
    if let Some(c) = p.glow { inputs["glow"] = json!(hex(c)) }
    let mut again = inputs.clone();
    if let Some(f) = p.faces { again["faces"] = json!(f) }
    if let Some(t) = p.texture { again["texture"] = json!(t) }
    let made = s.sub("recipe.run", json!({ "name": "Rocks", "inputs": inputs }))?;
    let raw = made["object"].as_str().or(made["objects"][0]["name"].as_str()).unwrap_or("Rocks").to_string();
    let name = unique_name(p.place.name.as_deref().unwrap_or(kind), |n| s.doc.objects.contains_key(n));
    let mut out = s.sub("asset.finish", json!({ "objects": raw, "name": name, "faces": p.faces.unwrap_or(*faces), "texture": p.texture.unwrap_or(512), "pivot": "origin" }))?;
    s.sub("object.delete", json!({ "objects": raw, "children": true }))?;
    let name = out["object"].as_str().unwrap_or(&name).to_string();
    let o = s.doc.object_mut(&name)?;
    o.props.insert(ROCK.into(), again);
    if let Some(l) = p.place.location { o.location = l.0 }
    if let Some(r) = p.place.rotation { o.rotation_euler = r.0.map(f32::to_radians) }
    if let Some(c) = &p.place.collection { s.sub("collection.link", json!({ "collection": c, "objects": name }))?; }
    if let Some(parent) = &p.place.parent { super::object::set_parent(s, &name, parent, None, true)?; }
    for k in ["made_of", "parts"] { out.as_object_mut().unwrap().shift_remove(k); }
    out["kind"] = json!(kind);
    Ok(out)
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Theme { Forest, Meadow, Desert, Swamp, Snow }
/// A handful of things that belong together, with room between them: `{"theme": "forest", "seed": 4, "count": 14}`. Then nature.export writes them and a scene with all of them.
#[derive(Deserialize, JsonSchema)]
struct MakeSet {
    /// forest, meadow, desert, swamp or snow
    theme: Theme,
    /// another number, another handful (default 1)
    seed: Option<u64>,
    /// how many things (default 12, at most 60)
    count: Option<usize>,
    /// the middle of them
    location: Option<Xyz>,
    /// nothing stands closer to the middle than this many metres: room for a house or a path (default 0)
    #[serde(default)]
    free: f32,
    /// natural (default) or low_poly; low_poly takes only trees and rocks
    #[serde(default)]
    style: Style,
}
fn set(s: &mut Session, p: MakeSet) -> Result<Value> {
    let count = p.count.unwrap_or(12);
    if !(1..=60).contains(&count) { return Err(Error::invalid(format!("`count` is 1 to 60, not {count}"))) }
    // operator, kind, the room it needs around it, more of its settings. The first ones come first
    let list: Vec<(&str, &str, f32, Value)> = match p.theme {
        Theme::Forest => vec![("tree", "oak", 3.6, json!({})), ("tree", "birch", 2.4, json!({})), ("rock", "boulder", 1.0, json!({ "moss": 0.6 })), ("plant", "bush", 1.0, json!({})), ("plant", "fern", 0.6, json!({})), ("tree", "pine", 2.8, json!({})), ("plant", "fern", 0.6, json!({})), ("plant", "mushroom", 0.3, json!({})), ("plant", "grass", 0.35, json!({})), ("plant", "bush", 1.0, json!({ "height": 0.9 })), ("tree", "sapling", 0.9, json!({})), ("plant", "tall_grass", 0.4, json!({})), ("rock", "pebbles", 0.6, json!({ "moss": 0.4 })), ("plant", "fern", 0.6, json!({}))],
        Theme::Meadow => vec![("plant", "grass", 0.35, json!({})), ("plant", "daisy", 0.35, json!({})), ("plant", "tall_grass", 0.4, json!({})), ("tree", "birch", 2.4, json!({})), ("plant", "poppy", 0.35, json!({})), ("plant", "bush", 1.0, json!({})), ("plant", "cornflower", 0.35, json!({})), ("rock", "boulder", 0.9, json!({ "size": 0.8 })), ("plant", "grass", 0.35, json!({})), ("plant", "daisy", 0.35, json!({}))],
        Theme::Desert => vec![("rock", "boulder", 1.2, json!({ "moss": 0.0, "color": "#b98f63" })), ("tree", "palm", 2.4, json!({})), ("rock", "slab", 1.1, json!({ "moss": 0.0, "color": "#bf9468" })), ("tree", "dead", 2.2, json!({ "height": 4.5 })), ("rock", "pebbles", 0.6, json!({ "moss": 0.0, "color": "#b08a62" })), ("plant", "tall_grass", 0.4, json!({ "height": 0.55 }))],
        Theme::Swamp => vec![("tree", "willow", 4.0, json!({})), ("plant", "reeds", 0.5, json!({})), ("tree", "dead", 2.4, json!({})), ("plant", "reeds", 0.5, json!({})), ("rock", "boulder", 1.0, json!({ "moss": 0.95, "color": "#6f6d5f" })), ("plant", "tall_grass", 0.4, json!({})), ("plant", "fern", 0.6, json!({})), ("plant", "mushroom", 0.3, json!({ "color": "#8a6a3a" })), ("plant", "reeds", 0.5, json!({}))],
        Theme::Snow => vec![("tree", "spruce", 2.4, json!({ "snow": true })), ("rock", "boulder", 1.0, json!({ "snow": 0.9, "moss": 0.0 })), ("tree", "spruce", 2.2, json!({ "snow": true, "age": 0.3 })), ("tree", "birch", 2.2, json!({ "season": "winter", "snow": true })), ("rock", "slab", 1.1, json!({ "snow": 0.9, "moss": 0.0 })), ("tree", "pine", 2.6, json!({ "snow": true })), ("tree", "dead", 2.0, json!({ "snow": true }))],
    };
    let low = p.style == Style::LowPoly;
    let list: Vec<_> = list.into_iter().filter(|x| !low || x.0 != "plant").collect();
    let seed = p.seed.unwrap_or(1);
    let mut r = Rng::new(seed ^ 0x5E7);
    let middle = p.location.map_or(Vec3::ZERO, |l| l.0);
    let mut wanted: Vec<(usize, f32)> = (0..count).map(|i| (i, list[i % list.len()].2)).collect();
    // the large ones choose first
    wanted.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut there: Vec<(Vec2, f32)> = vec![];
    let mut spots = vec![Vec2::ZERO; count];
    for (i, room) in wanted {
        let mut far = p.free + room;
        spots[i] = loop {
            let at = Vec2::from_angle(r.range(0.0, std::f32::consts::TAU)) * (p.free + room).max(far * r.f32().sqrt());
            if there.iter().all(|(q, k)| q.distance(at) > room + k) { break at }
            far += 0.12;
        };
        there.push((spots[i], room));
    }
    let mut made = vec![];
    for (i, at) in spots.iter().enumerate() {
        s.progress(i as f32 / count as f32, "Growing")?;
        let (op, kind, _, more) = &list[i % list.len()];
        let mut q = more.clone();
        q["kind"] = json!(kind);
        q["seed"] = json!(seed * 100 + (i / list.len()) as u64 * 7 + i as u64);
        q["location"] = xyz(middle + at.extend(0.0));
        q["rotation"] = json!([0, 0, num(r.range(0.0, 360.0))]);
        if low && *op == "tree" { q["style"] = json!("low_poly") }
        let v = s.sub(&format!("nature.{op}"), q)?;
        made.push(json!({ "object": v["object"], "kind": kind, "triangles": v["triangles"] }));
    }
    Ok(json!({ "theme": format!("{:?}", p.theme).to_lowercase(), "seed": seed, "things": made, "next": "nature.export writes all of them and one scene for Godot" }))
}

/// Write trees, plants, rocks and other assets of this scene for Godot into one folder: a scene for each kind of thing, and one with all of them where they stand here (not for a single thing). `{"path": "game/forest"}`.
#[derive(Deserialize, JsonSchema)]
struct ExportAll {
    /// the folder; its name becomes the name of the scene with everything
    path: String,
    /// default: all trees and plants that grew here, and all finished assets
    objects: Option<Names>,
}
fn export(s: &mut Session, p: ExportAll) -> Result<Value> {
    let names: Vec<String> = match &p.objects {
        Some(o) => s.targets(Some(o))?,
        None => s.doc.objects.iter().filter(|(_, o)| o.parent.is_none() && (grew(o) || o.props.contains_key("asset_look"))).map(|o| o.0.clone()).collect(),
    };
    if names.is_empty() { return Err(Error::invalid("nothing here grew or was finished: nature.tree, nature.plant, nature.rock or nature.set first")) }
    super::asset_export::together(s, &p.path, None, names, &json!({}), false)
}
