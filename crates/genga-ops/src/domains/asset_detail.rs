//! Fine surface detail for a finished model: leather grain, stitches, scratches, pores. Close-ups of it are taken from
//! all sides, the picture model draws them again with finer surfaces, and [`genga_gen::detail`] brings what is new
//! back as colour, relief and roughness.

use super::mesh::remake::{self, BakeOptions, Look, Map};
use crate::{
    pictures::{png, sheet, store},
    *,
};
use genga_core::{glam::Affine3A, *};
use genga_gen::{
    detail::{self, Close, Groups, Maps, Model, Plan, SIDE, Skin},
    engine::{self, After, View},
};
use genga_geo::bake::Layout;
use image::RgbaImage;
use schemars::JsonSchema;
use serde::Deserialize;
use std::path::PathBuf;

mod stuff;
#[cfg(test)]
mod tests;

pub(crate) fn register(r: &mut Registry) {
    r.op("asset.detail", detail);
}

/// Give a finished, textured model fine surface detail: leather grain, stitched seams, scratches, dents, pores.
///
/// Close-ups from all sides are drawn again with finer surfaces and come back as colour, relief and roughness; shape, UV map and the colours of larger areas stay. For figures, animals, chests, swords, houses: everything with one set of textures (asset.create, asset.finish, gen.model). It works best when it knows what things are made of: `{"object": "goblin", "materials": {"helmet": "iron", "belt": "brown leather", "red cloth": "wool"}}`. Without that it goes by names and colours, and leaves out what it cannot know; `materials` in the answer says what it took them for. Look at the picture: in a wrong place name the material and call it again after an undo. Eyes and mouth stay untouched, toon models too. What a figure of asset.create holds comes along. Needs an NVIDIA card and `gen.setup {"for": "views"}`; two to four minutes.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DetailP {
    object: Option<String>,
    /// what it is: "a goblin warrior with an iron helmet". Default: known from asset.create, or its name
    words: Option<String>,
    /// what is made of what: {"helmet": "iron", "red parts": "wool"}, or a sentence: "the helmet is iron, the belt is brown leather". A part or a colour says where it is
    materials: Option<Materials>,
    /// 0 to 1 (default 0.7)
    amount: Option<f32>,
    /// pixels per side. Default: as it is, or 4096 when a pixel is coarse for the size of the model
    texture: Option<u32>,
    /// close-ups at most (default 18); each takes about ten seconds
    views: Option<usize>,
    seed: Option<u64>,
    /// only tell what it would take everything for; a few seconds, nothing changes
    #[serde(default)]
    plan: bool,
}
#[derive(Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
enum Materials {
    Each(serde_json::Map<String, Value>),
    Say(String),
}
/// Close-ups at most.
const VIEWS: usize = 18;
/// A pixel of the texture may be this large, as part of the size of the model.
const COARSE: f32 = 4.5e-4;
const DETAIL: &str = "asset_detail";

/// The model as one surface in the world.
struct Thing {
    objects: Vec<String>,
    /// alone in a document, at rest and without lamps
    doc: Doc,
    mesh: RenderMesh,
    /// the triangles with the main material; the others only stand in the way
    own: RenderMesh,
    is_own: Vec<bool>,
    material: String,
    /// names of the stiff parts, and per triangle: 0 = none of them
    parts: Vec<String>,
    part: Vec<u8>,
    /// the last part is what would be a helmet, but it may as well be hair
    maybe: bool,
    free: Vec<f32>,
    face: Vec<f32>,
    /// between the eyes, and how far they are apart
    eyes: Option<(Vec3, f32)>,
}
fn gather(s: &mut Session, object: &str) -> Result<Thing> {
    let mut doc = s.doc.bare();
    let look = |d: &Doc, n: &str| -> Vec<String> {
        let (Ok(o), Ok(m)) = (d.object(n), d.mesh_of(n)) else { return vec![] };
        (0..m.materials.len().max(o.materials.len())).filter_map(|i| o.materials.get(i).cloned().flatten().or_else(|| m.materials.get(i).cloned().flatten())).collect()
    };
    // lids and wheels share the textures of the body; what is held has its own
    let worn = look(&doc, object);
    let objects: Vec<String> = doc.with_descendants(object).into_iter().filter(|n| n == object || !doc.objects[n].hide_render && !look(&doc, n).is_empty() && look(&doc, n).iter().all(|m| worn.contains(m))).collect();
    let all: Vec<String> = doc.objects.keys().cloned().collect();
    for n in &all {
        let o = doc.object_mut(n)?;
        let shown = objects.contains(n);
        (o.hide_render, o.hide_viewport) = (!shown, !shown);
        if shown {
            o.modifiers.retain(|m| !matches!(m.kind, ModifierKind::Armature { .. }));
            o.shape_keys.clear();
        }
    }
    let glass: Vec<String> = worn.iter().filter(|m| remake::clear(&doc, m).is_some()).cloned().collect();
    for m in &worn {
        let t = &mut doc.material_mut(m)?.node_tree;
        if glass.contains(m) {
            *t = NodeTree::principled();
        }
        if let Some(n) = t.main_shader() {
            for (socket, value) in [("Alpha", 0.0), ("Emission Strength", 0.0)] {
                if t.nodes[&n].def().input(socket).is_some() && (socket != "Alpha" || glass.contains(m)) {
                    t.unlink(&n, socket);
                    t.nodes[&n].set_input(socket, &json!(value))?;
                }
            }
        }
    }
    let frame = doc.scene.frame_current;
    let e = s.eval_render(&doc, frame);
    let mut l = Look::default();
    let (mut parts, mut part, mut eyes, mut lips): (Vec<String>, Vec<u8>, Vec<(Vec3, f32)>, Vec<f32>) = (vec![], vec![], vec![], vec![]);
    let mut met: Vec<&str> = vec![];
    for i in e.instances.iter().filter(|i| objects.iter().any(|n| **n == *i.object)) {
        // a second copy of the same thing would only be painted twice
        if met.contains(&&*i.object) { continue }
        met.push(&i.object);
        let mut m = (*i.mesh).clone();
        let keep: Vec<bool> = m.tri_material.iter().map(|t| !i.materials.get(*t as usize).cloned().flatten().is_some_and(|n| glass.contains(&n))).collect();
        if keep.contains(&false) {
            fn some<T: Copy>(b: &mut Buf<T>, keep: &[bool]) { *b = b.iter().zip(keep).filter(|(_, k)| **k).map(|(t, _)| *t).collect::<Vec<T>>().into() }
            some(&mut m.indices, &keep);
            some(&mut m.tri_material, &keep);
            some(&mut m.tri_face, &keep);
        }
        let source = e.objects.get(&*i.object).and_then(|o| o.mesh.clone());
        let stiff: Vec<(u32, u8)> = source.iter().flat_map(|m| m.vertex_groups.iter().enumerate()).filter_map(|(g, n)| {
            let n = n.strip_prefix("stiff.")?;
            let at = parts.iter().position(|p| p == n).unwrap_or_else(|| { parts.push(n.to_string()); parts.len() - 1 });
            Some((g as u32, at as u8 + 1))
        }).collect();
        let of = |v: u32| -> u8 { source.as_ref().and_then(|m| { let v = *i.mesh.vert_source.get(v as usize)? as usize; (v < m.vert_count()).then(|| m.deform.of(v))?.iter().filter(|w| w.weight > 0.5).find_map(|w| stiff.iter().find(|s| s.0 == w.group)).map(|s| s.1) }).unwrap_or(0) };
        let per: Vec<u8> = if stiff.is_empty() { vec![0; m.positions.len()] } else { (0..m.positions.len() as u32).map(of).collect() };
        part.extend(m.indices.iter().map(|t| { let [a, b, c] = t.map(|v| per[v as usize]); if a == b || a == c { a } else { b } }));
        let to = i.transform;
        if let Some(j) = s.doc.object(&i.object)?.props.get("joints") {
            let point = |v: &Value| serde_json::from_value::<[f32; 3]>(v.clone()).ok().map(|p| to.transform_point3(p.into()));
            eyes.extend(["LeftEye", "RightEye"].iter().filter_map(|n| { let (a, b) = (point(&j[*n]["head"])?, point(&j[*n]["tail"])?); (a.distance(b) > 0.0).then_some((a, a.distance(b))) }));
        }
        // lips are what moves for "ou" and "ee"
        let data = s.doc.mesh_of(&i.object)?;
        let mut moves = vec![0f32; data.vert_count()];
        for k in data.shape_keys.iter().filter(|k| ["ou", "ee", "ih"].contains(&&*k.name) && k.positions.len() == data.vert_count()) {
            let far: Vec<f32> = k.positions.iter().zip(data.positions.iter()).map(|(a, b)| a.distance(*b)).collect();
            let most = far.iter().copied().fold(0.0, f32::max).max(1e-9);
            moves.iter_mut().zip(&far).for_each(|(m, f)| *m = m.max(f / most));
        }
        lips.extend((0..m.positions.len()).map(|v| m.vert_source.get(v).and_then(|v| moves.get(*v as usize)).copied().unwrap_or(0.0)));
        l.add(&m, to, i.materials.iter().cloned());
    }
    if l.mesh.indices.is_empty() {
        return Err(Error::invalid(format!("\"{object}\" shows no faces; is it hidden?")));
    }
    if l.mesh.uvs.is_empty() {
        return Err(Error::invalid(format!("\"{object}\" has no UV map and so no place for detail; asset.finish {{\"objects\": \"{object}\"}} makes a light asset with one set of textures of it, then call asset.detail for that")));
    }
    // the material that covers most of it
    let area = |t: &[u32; 3]| { let [a, b, c] = t.map(|v| l.mesh.positions[v as usize]); (b - a).cross(c - a).length() };
    let slot = |i: usize| l.materials[l.mesh.tri_material[i] as usize].clone();
    let mut sizes: Vec<(String, f32)> = vec![];
    for (i, t) in l.mesh.indices.iter().enumerate() {
        let Some(m) = slot(i) else { continue };
        match sizes.iter_mut().find(|x| x.0 == m) { Some(x) => x.1 += area(t), None => sizes.push((m, area(t))) }
    }
    let Some((material, _)) = sizes.iter().max_by(|a, b| a.1.total_cmp(&b.1)).cloned() else {
        return Err(Error::invalid(format!("\"{object}\" has no material; give it one, or make it with asset.create or asset.finish")));
    };
    let others: Vec<&str> = sizes.iter().filter(|x| x.0 != material).map(|x| &*x.0).collect();
    if !others.is_empty() {
        s.note(format!("only the material \"{material}\" gets detail, {} stay{} as it is; asset.finish makes one material of several", others.iter().map(|m| format!("\"{m}\"")).collect::<Vec<_>>().join(", "), if others.len() == 1 { "s" } else { "" }));
    }
    let is_own: Vec<bool> = (0..l.mesh.indices.len()).map(|i| slot(i).as_ref() == Some(&material)).collect();
    let outside = l.mesh.indices.iter().zip(&is_own).filter(|(t, o)| **o && t.iter().any(|v| { let u = l.mesh.uvs[*v as usize]; !(u.min_element() > -0.002 && u.max_element() < 1.002) })).count();
    if outside > 0 {
        return Err(Error::invalid(format!("the texture of \"{object}\" repeats itself ({outside} triangles reach over its edge), so a place on the model has no pixels of its own; asset.finish {{\"objects\": \"{object}\"}} gives it a texture that does not repeat, then call asset.detail for that")));
    }
    let own = RenderMesh { indices: l.mesh.indices.iter().zip(&is_own).filter(|(_, o)| **o).map(|(t, _)| *t).collect::<Vec<_>>().into(), tri_material: Buf::new(), tri_face: Buf::new(), ..l.mesh.clone() };
    // eyes and lids stay, the skin around them gets only the finest things
    let middle = if eyes.len() == 2 { Some(((eyes[0].0 + eyes[1].0) * 0.5, eyes[0].0.distance(eyes[1].0))) } else { None };
    let soft = |a: f32, b: f32, x: f32| { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
    let free = l.mesh.positions.iter().zip(&lips).map(|(p, m)| eyes.iter().map(|(c, r)| soft(r * 1.15, r * 1.5, p.distance(*c))).fold(1.0 - soft(0.25, 0.6, *m), f32::min)).collect();
    let face = l.mesh.positions.iter().map(|p| middle.map_or(0.0, |(m, d)| 1.0 - soft(d * 1.5, d * 2.2, p.distance(m - Vec3::Z * d * 0.4)))).collect();
    Ok(Thing { objects, doc, mesh: l.mesh, own, is_own, material, parts, part, maybe: false, free, face, eyes: middle })
}

/// What is worn on a head that was made alone is no stiff part. When the words know of it, or somebody who fights has
/// something grey there, what is above the eyes becomes one.
fn hat(t: &mut Thing, kind: &str, what: &str, words: &str) {
    let Some((mid, d)) = t.eyes.filter(|_| kind == "human" && !t.parts.iter().any(|p| stuff::HATS.contains(&p.split('_').next().unwrap_or_default()))) else { return };
    let said = stuff::words_of(words);
    let told = stuff::HATS.iter().find(|h| said.iter().any(|w| w == *h));
    t.maybe = told.is_none();
    let Some(name) = told.or_else(|| stuff::words_of(what).iter().any(|w| stuff::FIGHTERS.split(' ').any(|f| f == w)).then_some(&"helmet")) else { return };
    t.parts.push(name.to_string());
    let at = t.parts.len() as u8;
    for (v, part) in t.mesh.indices.iter().zip(&mut t.part).filter(|(_, p)| **p == 0) {
        let q = v.iter().map(|v| t.mesh.positions[*v as usize]).sum::<Vec3>() / 3.0 - mid;
        // lower behind than in front
        if q.z > d * 0.35 - (q.y - 0.5 * d).clamp(0.0, 2.5 * d) * 0.6 && q.truncate().length() < d * 4.5 { *part = at }
    }
}

// ---------------------------------------------------------------- the pictures on it

const SOCKETS: [(Map, &str); 4] = [(Map::Color, "Base Color"), (Map::Roughness, "Roughness"), (Map::Metallic, "Metallic"), (Map::Normal, "Normal")];
/// The picture that hangs directly on a socket, with a normal map node between for the relief.
fn picture_on(d: &Doc, material: &str, socket: &str) -> Option<String> {
    let t = &d.materials.get(material)?.node_tree;
    let l = t.input_link(&t.main_shader()?, socket)?;
    let (mut id, mut n) = (&l.from_node, t.nodes.get(&l.from_node)?);
    if n.kind == "ShaderNodeNormalMap" {
        if t.input_link(id, "Strength").is_some() || n.inputs.get("Strength").is_some_and(|v| json!(v).as_f64() != Some(1.0)) {
            return None;
        }
        id = &t.input_link(id, "Color")?.from_node;
        n = t.nodes.get(id)?;
    } else if l.from_socket != "Color" {
        return None;
    }
    (n.kind == "ShaderNodeTexImage" && t.input_link(id, "Vector").is_none()).then(|| n.props.get("image")?.as_str().map(String::from))?.filter(|i| d.images.contains_key(i))
}
fn read_maps(s: &mut Session, t: &Thing) -> Result<Maps> {
    let plain = |c: [u8; 3]| RgbaImage::from_pixel(1, 1, image::Rgba([c[0], c[1], c[2], 255]));
    let direct = |s: &Session, m: Map, socket: &str| -> Option<RgbaImage> {
        if let Some(i) = picture_on(&s.doc, &t.material, socket) {
            return genga_gen::picture::decode(&s.doc.images[&i].packed).ok();
        }
        let tree = &s.doc.materials.get(&t.material)?.node_tree;
        if tree.input_link(&tree.main_shader()?, socket).is_some() {
            return None;
        }
        Some(match m {
            Map::Color => plain(color::linear_to_srgb8(genga_io::paint::paint(&s.doc, &t.material, 64).color.truncate().to_array())),
            Map::Normal => plain([128, 128, 255]),
            _ => plain([(genga_io::paint::level(&s.doc, &t.material, socket, 64).at(Vec2::ZERO) * 255.0).round() as u8; 3]),
        })
    };
    let all: Vec<Option<RgbaImage>> = SOCKETS.iter().map(|(m, n)| direct(s, *m, n)).collect();
    if let [Some(color), Some(roughness), Some(metallic), Some(normal)] = <[_; 4]>::try_from(all).unwrap_or_default() {
        return Ok(Maps { color, roughness, metallic, normal });
    }
    // more than plain pictures: work them out first
    let size = s.doc.materials.get(&t.material).into_iter().flat_map(|m| m.node_tree.nodes.values()).filter_map(|n| s.doc.images.get(n.props.get("image")?.as_str()?)).filter_map(|i| genga_gen::picture::decode(&i.packed).ok()).map(|i| i.width()).max().unwrap_or(2048).clamp(1024, 4096);
    let mut from = Look::default();
    from.add(&t.own, Affine3A::IDENTITY, [Some(t.material.clone())].into_iter());
    from.mesh.tri_material = vec![0; t.own.indices.len()].into();
    let span = t.own.bounds.size().length();
    let doc = s.doc.clone();
    let b = remake::bake(s, &doc, &from, &t.own, &BakeOptions { maps: Map::LOOK.to_vec(), size, reach: span * 1e-3, far: span, rays: 8, during: (0.01, 0.05) })?;
    let mut b: Vec<RgbaImage> = b.maps.into_iter().map(|m| m.1).collect();
    let (normal, metallic, roughness, color) = (b.pop(), b.pop(), b.pop(), b.pop());
    let get = |i: Option<RgbaImage>| i.ok_or_else(|| Error::other("a picture is missing"));
    Ok(Maps { color: get(color)?, roughness: get(roughness)?, metallic: get(metallic)?, normal: get(normal)? })
}
/// The new pictures into the material: in the place of the old ones, or as new ones where there were none.
fn put_maps(s: &mut Session, t: &Thing, maps: Maps) -> Result<serde_json::Map<String, Value>> {
    let mut out = serde_json::Map::new();
    for ((m, socket), i) in SOCKETS.iter().zip([maps.color, maps.roughness, maps.metallic, maps.normal]) {
        let packed: Buf<u8> = png(&i).into();
        let old = picture_on(&s.doc, &t.material, socket);
        // a picture that other materials use as well stays as it is
        let uses = |n: &str| s.doc.materials.values().flat_map(|m| m.node_tree.nodes.values()).filter(|x| x.props.get("image").and_then(|v| v.as_str()) == Some(n)).count();
        let name = match old.filter(|n| uses(n) == 1) {
            Some(n) => {
                let image = s.doc.image_mut(&n)?;
                (image.packed, image.filepath) = (packed, Default::default());
                n
            }
            None => {
                let image = Image { packed, colorspace: if *m == Map::Color { ColorSpace::Srgb } else { ColorSpace::NonColor }, ..Default::default() };
                let n = s.doc.add_image(&format!("{} {}", t.material, m.name()), image);
                let tree = &mut s.doc.material_mut(&t.material)?.node_tree;
                let shader = tree.main_shader().ok_or_else(|| Error::other("no shader"))?;
                tree.unlink(&shader, socket);
                let mut x = Node::new("ShaderNodeTexImage")?;
                x.set_prop("image", &json!(n))?;
                x.label = m.name().into();
                let x = tree.add(x);
                if *m == Map::Normal {
                    let k = tree.add(Node::new("ShaderNodeNormalMap")?);
                    tree.link(&x, "Color", &k, "Color")?;
                    tree.link(&k, "Normal", &shader, "Normal")?;
                } else {
                    tree.link(&x, "Color", &shader, socket)?;
                }
                tree.arrange();
                n
            }
        };
        out.insert(m.name().into(), json!(name));
    }
    Ok(out)
}

// ---------------------------------------------------------------- what is what

/// Something that has a name: a part or a colour, or one colour on one part.
struct Named {
    noun: String,
    /// the words of the caller for the material
    of: Option<String>,
    stuff: &'static stuff::Stuff,
    /// (part, group of colours)
    cells: Vec<(usize, usize)>,
}
struct Known {
    named: Vec<Named>,
    skins: Vec<Vec<Skin>>,
    /// what each close-up shows: share of every cell
    shown: Vec<Vec<Vec<f32>>>,
}
fn know(s: &mut Session, t: &Thing, maps: &Maps, plan: &Plan, kind: &str, what: &str, words: &str, materials: Option<&Materials>) -> (Groups, Known) {
    let views: Vec<Vec<(Vec3, u32)>> = plan.closes.iter().map(|c| detail::seen(&t.mesh, &maps.color, c).into_iter().filter(|x| t.is_own[x.1 as usize]).collect()).collect();
    let metal: Vec<Vec<(Vec3, u32)>> = plan.closes.iter().map(|c| detail::seen(&t.mesh, &maps.metallic, c).into_iter().filter(|x| t.is_own[x.1 as usize]).collect()).collect();
    let groups = Groups::of(&views.iter().flatten().map(|x| x.0).collect::<Vec<_>>());
    let (np, ng) = (t.parts.len() + 1, groups.len());
    let (floor, tall) = (t.mesh.bounds.min.z, t.mesh.bounds.size().z.max(1e-6));
    // how high each colour lies that is on no part, in twentieths
    let mut high = vec![[0f32; 20]; ng];
    let mut looks: Vec<stuff::Look> = groups.colors.iter().map(|c| stuff::Look { color: *c, ..Default::default() }).collect();
    let (mut faces, mut tops) = (vec![0f32; ng], vec![0f32; ng]);
    let mut cells = vec![vec![0f32; ng]; np];
    let mut shown = vec![];
    for (v, m) in views.iter().zip(&metal) {
        let mut own = vec![vec![0f32; ng]; np];
        for ((c, tri), (k, _)) in v.iter().zip(m) {
            let (g, p) = (groups.nearest(*c), t.part[*tri as usize] as usize);
            own[p][g] += 1.0 / v.len() as f32;
            cells[p][g] += 1.0;
            let l = &mut looks[g];
            l.share += 1.0;
            // the picture of the metal is no colour: a fifth of it
            l.metal += (k.x > 18.0) as u8 as f32;
            l.armour += (p > 0 && !(t.maybe && p + 1 == np)) as u8 as f32;
            let vert = t.mesh.indices[*tri as usize][0] as usize;
            let z = (t.mesh.positions[vert].z - floor) / tall;
            if p == 0 { high[g][((z * 20.0) as usize).min(19)] += 1.0 }
            if let Some((mid, d)) = t.eyes {
                let q = t.mesh.positions[vert] - mid;
                // cheeks, nose and mouth
                if q.z < -0.1 * d && q.z > -1.1 * d && q.x.abs() < 1.1 * d && q.y < d && t.free[vert] > 0.9 { faces[g] += 1.0 }
                if q.z > d * 1.1 && q.truncate().length() < d * 2.5 { tops[g] += 1.0 }
            }
        }
        shown.push(own);
    }
    let all: f32 = looks.iter().map(|l| l.share).sum::<f32>().max(1.0);
    let (face, top): (f32, f32) = (faces.iter().sum::<f32>().max(1.0), tops.iter().sum::<f32>().max(1.0));
    let hue = |c: Vec3| c.z.atan2(c.y).to_degrees();
    let chroma = |c: Vec3| c.y.hypot(c.z);
    let main = (0..ng).max_by(|a, b| faces[*a].total_cmp(&faces[*b])).filter(|_| face > 50.0);
    let green = ["goblin", "orc", "troll", "ogre", "zombie", "frog"].iter().any(|w| stuff::words_of(what).iter().any(|x| x == w));
    let hat = !t.maybe && t.parts.iter().any(|p| stuff::HATS.contains(&p.split('_').next().unwrap_or_default()));
    for (g, l) in looks.iter_mut().enumerate() {
        let n = l.share.max(1.0);
        (l.metal, l.armour, l.share) = (l.metal / n, l.armour / n, l.share / all);
        let turn = |a: f32, b: f32| ((a - b + 540.0).rem_euclid(360.0) - 180.0).abs();
        // the same hue in another light is still skin
        l.skin = l.armour < 0.5 && (green && (92.0..150.0).contains(&hue(l.color)) && chroma(l.color) > 9.0 || match main {
            Some(m) => g == m || faces[g] / face > 0.15 && l.color.x > 25.0 || chroma(l.color) > 9.0 && chroma(groups.colors[m]) > 12.0 && turn(hue(l.color), hue(groups.colors[m])) < 16.0 && (chroma(l.color) - chroma(groups.colors[m])).abs() < 32.0,
            None => false,
        });
        l.hair = !hat && !l.skin && tops[g] / top > 0.3 && t.eyes.is_some();
        let whole = high[g].iter().sum::<f32>().max(1.0);
        l.place = ["boots", "trousers", "shirt"].into_iter().find(|w| { let (lo, hi) = stuff::worn(w).unwrap(); (0..20).filter(|i| (lo..hi).contains(&((*i as f32 + 0.5) / 20.0))).map(|i| high[g][i]).sum::<f32>() > 0.65 * whole }).unwrap_or_default();
    }
    // what is seen, then what the words say, then what the caller says
    let mut stuffs: Vec<Vec<Option<&'static stuff::Stuff>>> = vec![vec![None; ng]; np];
    let mut named: Vec<Named> = vec![];
    for (g, l) in looks.iter().enumerate() {
        for p in 0..np {
            // each stiff part by itself: the grey of a plate is iron, the same grey on a trouser is not
            let perhaps = t.maybe && p + 1 == np;
            let stiff = p > 0 && !(perhaps && (l.color.x < 32.0 || chroma(l.color) > 11.0));
            let look = stuff::Look { armour: stiff as u8 as f32, skin: l.skin && (p == 0 || perhaps), hair: l.hair && !stiff && (perhaps || !t.maybe), ..*l };
            let Some((m, noun)) = stuff::guess(kind, what, &look).filter(|_| cells[p][g] > 0.0) else { continue };
            stuffs[p][g] = Some(stuff::get(m));
            match named.iter_mut().find(|n| n.stuff.name == m && n.noun == noun) {
                Some(n) => n.cells.push((p, g)),
                None => named.push(Named { noun: noun.into(), of: None, stuff: stuff::get(m), cells: vec![(p, g)] }),
            }
        }
    }
    let said: Vec<(String, String, bool)> = stuff::inside(words).into_iter().map(|(a, b)| (a, b, false)).chain(match materials {
        None => vec![],
        Some(Materials::Say(t)) => stuff::told(t),
        Some(Materials::Each(m)) => m.iter().map(|(k, v)| (k.clone(), v.as_str().map_or_else(|| v.to_string(), String::from))).collect(),
    }.into_iter().map(|(a, b)| (a, b, true))).collect();
    let same = |a: &str, b: &str| a == b || a.strip_suffix('s') == Some(b) || b.strip_suffix('s') == Some(a);
    for (what, of, loud) in said {
        let Some((m, _)) = stuff::named(&of).or_else(|| stuff::named(&what)) else {
            s.note(format!("\"{of}\" is no material that is known here, so \"{what}\" goes by its looks; known are {}", stuff::names().collect::<Vec<_>>().join(", ")));
            continue;
        };
        let say = stuff::words_of(&format!("{what} {of}"));
        let on: Vec<usize> = (1..np).filter(|p| { let n = &t.parts[p - 1]; let called = stuff::words_of(&format!("{} {}", n.replace(['_', '.'], " "), stuff::part(n))); stuff::words_of(&what).iter().any(|w| called.iter().any(|c| same(w, c)) || ["armour", "armor"].contains(&&**w)) }).collect();
        let tinted: Vec<usize> = (0..ng).filter(|g| say.iter().any(|w| stuff::is_color(w, groups.colors[*g]))).collect();
        let is = |list: &[&str]| say.iter().any(|w| list.contains(&&**w));
        let body: Vec<usize> = (0..ng).filter(|g| looks[*g].skin && is(&["skin", "face", "body", "fur"]) || looks[*g].hair && is(&["hair"])).collect();
        let cells: Vec<(usize, usize)> = if !on.is_empty() {
            let (tinted, looks, cells) = (&tinted, &looks, &cells);
            on.iter().flat_map(|p| { let sum = cells[*p].iter().sum::<f32>().max(1.0); let looks = &looks; (0..ng).filter(move |g| cells[*p][*g] / sum > 0.1 && if tinted.is_empty() { !looks[*g].skin } else { tinted.contains(g) }).map(|g| (*p, g)).collect::<Vec<_>>() }).collect()
        } else {
            // boots, trousers: the main colour at that height, when it is mostly there
            let place = stuff::worn(&what).filter(|_| kind == "human" && tinted.is_empty()).and_then(|(lo, hi)| {
                let there = |g: usize| -> f32 { (0..20).filter(|i| (lo..hi).contains(&((*i as f32 + 0.5) / 20.0))).map(|i| high[g][i]).sum() };
                (0..ng).filter(|g| !looks[*g].skin).max_by(|a, b| there(*a).total_cmp(&there(*b))).filter(|g| there(*g) > 0.55 * high[*g].iter().sum::<f32>())
            });
            let place: Vec<usize> = place.into_iter().collect();
            let from = if !place.is_empty() { &place } else if body.is_empty() { &tinted } else { &body };
            from.iter().flat_map(|g| (0..np).map(move |p| (p, *g))).collect()
        };
        if cells.is_empty() {
            if loud {
                s.note(format!("where \"{what}\" is could not be told; say its colour as well: {{\"red {what}\": \"{of}\"}}. The main colours are {}", groups.colors.iter().map(|c| stuff::color(*c)).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(", ")));
            }
            continue;
        }
        // a stiff part keeps what is known about it, unless it is meant
        let cells: Vec<(usize, usize)> = if on.is_empty() { cells.into_iter().filter(|c| c.0 == 0 || loud && !tinted.is_empty()).collect() } else { cells };
        cells.iter().for_each(|(p, g)| stuffs[*p][*g] = Some(m));
        named.iter_mut().for_each(|n| n.cells.retain(|c| !cells.contains(c)));
        named.push(Named { noun: what, of: Some(of), stuff: m, cells });
    }
    named.retain(|n| !n.cells.is_empty());
    let skins = stuffs.iter().map(|p| p.iter().map(|m| m.map_or(stuff::UNKNOWN, |m| m.skin())).collect()).collect();
    (groups, Known { named, skins, shown })
}
fn list(all: &[String]) -> String {
    match all { [] => String::new(), [a] => a.clone(), [a @ .., b] => format!("{} and {b}", a.join(", ")) }
}
/// The names of the colours among some cells of a close-up, the largest first.
fn colors(cells: &[(usize, usize)], shown: &[Vec<f32>], groups: &Groups) -> (String, f32) {
    let mut by: Vec<(&str, f32)> = vec![];
    for (p, g) in cells {
        let name = stuff::color(groups.colors[*g]);
        match by.iter_mut().find(|x| x.0 == name) { Some(x) => x.1 += shown[*p][*g], None => by.push((name, shown[*p][*g])) }
    }
    let sum: f32 = by.iter().map(|x| x.1).sum();
    by.sort_by(|a, b| b.1.total_cmp(&a.1));
    (list(&by.iter().take(3).enumerate().filter(|(i, x)| *i == 0 || x.1 > 0.2 * sum).map(|(_, x)| x.0.to_string()).collect::<Vec<_>>()), sum)
}
/// The words for one close-up: only what is in it, by colour and surface. What it is a picture of is not said: a painter who
/// hears "a goblin" adds the head that is not in the frame, and "trousers" become new trousers.
fn describe(t: &Thing, k: &Known, groups: &Groups, close: &Close, view: usize) -> String {
    let shown = &k.shown[view];
    // the same surface under several names is one
    let mut all: Vec<(String, Option<&str>, &stuff::Stuff, Vec<(usize, usize)>)> = vec![];
    for n in &k.named {
        let noun = stuff::surface(&n.noun, n.of.as_deref(), n.stuff);
        match all.iter_mut().find(|x| x.0 == noun && x.1 == n.of.as_deref() && x.2.name == n.stuff.name) {
            Some(x) => x.3.extend(&n.cells),
            None => all.push((noun, n.of.as_deref(), n.stuff, n.cells.clone())),
        }
    }
    let mut says: Vec<(f32, String)> = vec![];
    for (noun, of, stuff, cells) in &all {
        let (tint, share) = colors(cells, shown, groups);
        if share < 0.015 {
            continue;
        }
        let own = of.is_some_and(|o| stuff::words_of(&format!("{o} {noun}")).iter().any(|w| groups.colors.iter().any(|c| stuff::is_color(w, *c))));
        says.push((share, stuff::sentence(if own { "" } else { &tint }, noun, *of, stuff)));
    }
    let known: Vec<(usize, usize)> = k.named.iter().flat_map(|n| n.cells.iter().copied()).collect();
    let rest: Vec<(usize, usize)> = (0..shown.len()).flat_map(|p| (0..groups.len()).map(move |g| (p, g))).filter(|c| !known.contains(c)).collect();
    let (tint, share) = colors(&rest, shown, groups);
    if share > 0.06 {
        says.push((share, format!("The {tint} places keep their colour and their material.")));
    }
    says.sort_by(|a, b| b.0.total_cmp(&a.0));
    let [_, _, d] = close.axes();
    if t.eyes.is_some_and(|(m, _)| { let c = Close::on(m, close.azimuth, close.elevation, close.size).center - close.center; c.abs().max_element() < close.size * 0.5 && d.y < 0.3 }) {
        says.push((0.0, "The face stays young and smooth, the eyes and the mouth stay exactly as they are.".into()));
    }
    format!("The same picture with much finer surface detail. {} All shapes, places and colours stay the same. Soft even light, plain light grey background.", says.into_iter().take(8).map(|x| x.1).collect::<Vec<_>>().join(" "))
}

// ---------------------------------------------------------------- pictures of it

/// Close-ups of a document in soft, even light.
fn shoot(s: &mut Session, doc: &Doc, closes: &[Close], span: f32, during: (f32, f32)) -> Result<Vec<RgbaImage>> {
    let mut t = Session::with(doc.bare());
    t.recording = false;
    if let Some(r) = s.take_renderer() {
        t.give_renderer(r);
    }
    let mut go = |s: &mut Session| -> Result<Vec<RgbaImage>> {
        t.call("world.set", json!({ "color": "#ffffff", "strength": 0.7 }))?;
        {
            let c = t.doc.scene_mut();
            (c.view, c.post) = (ViewSettings { view_transform: ViewTransform::Standard, ..Default::default() }, Default::default());
            let r = &mut c.render;
            *r = RenderSettings { resolution_x: SIDE, resolution_y: SIDE, resolution_percentage: 100, samples: 64, use_denoising: true, use_motion_blur: false, film_transparent: false, ..Default::default() };
        }
        closes
            .iter()
            .enumerate()
            .map(|(i, c)| {
                s.progress(during.0 + (during.1 - during.0) * i as f32 / closes.len() as f32, "Taking close-ups")?;
                let [r, u, d] = c.axes();
                let (at, away) = (r * c.center.x + u * c.center.y, span * 2.0);
                // from the camera, a little from the upper left: enough to tell what is raised
                let lamp = d - r * 0.7 + u * 0.8;
                let cam = t.call("camera.add", json!({ "name": "Close", "type": "ORTHO", "ortho_scale": c.size, "location": (at + d * away).to_array(), "rotation": [90.0 - c.elevation.to_degrees(), 0.0, c.azimuth.to_degrees()] }))?.result["objects"][0]["name"].clone();
                let sun = t.call("light.add", json!({ "type": "SUN", "name": "Close light", "location": (at + lamp * away).to_array(), "target": at.to_array(), "energy": 1.4, "angle": 60 }))?.result["objects"][0]["name"].clone();
                if let ObjectData::Camera(n) = &t.doc.object(cam.as_str().unwrap_or_default())?.data.clone() {
                    let x = t.doc.camera_mut(n)?;
                    (x.clip_start, x.clip_end) = (span * 0.01, span * 6.0);
                }
                t.call("camera.active", json!({ "camera": cam }))?;
                let e = t.eval();
                let p = t.renderer()?.picture(&e)?;
                t.call("object.delete", json!({ "objects": [cam, sun] }))?;
                Ok(p)
            })
            .collect()
    };
    let out = go(s);
    if let Some(r) = t.take_renderer() {
        s.give_renderer(r);
    }
    out
}
/// Drawings that are kept: another amount or another mixture of the same drawings takes seconds, not minutes.
const KEPT: usize = 80;
/// Let every close-up be drawn again after its words. What was drawn for the same picture and words is taken as it is.
fn draw(s: &mut Session, all: &[(&RgbaImage, &str)], seed: u64) -> Result<(Vec<PathBuf>, u64)> {
    use std::hash::{Hash, Hasher};
    let dir = std::env::temp_dir().join("genga/detail");
    std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
    let files: Vec<(PathBuf, PathBuf)> = all
        .iter()
        .enumerate()
        .map(|(i, (p, w))| {
            let mut h = std::hash::DefaultHasher::new();
            (p.as_raw(), w, seed + i as u64, SIDE).hash(&mut h);
            let key = format!("{:016x}", h.finish());
            (dir.join(format!("{key}-from.png")), dir.join(format!("{key}.png")))
        })
        .collect();
    let new: Vec<usize> = (0..all.len()).filter(|i| !files[*i].1.is_file()).collect();
    let mut memory = 0;
    if !new.is_empty() {
        for i in &new {
            std::fs::write(&files[*i].0, png(all[*i].0)).map_err(|e| Error::io(&files[*i].0, e))?;
        }
        // now and then a drawing is zoomed or shows something else: those are drawn once more
        let mut left = new.clone();
        let mut like = vec![-1f32; all.len()];
        for round in 0..2u64 {
            let part = |f: f32| if round == 0 { 0.12 + 0.55 * f } else { 0.67 + 0.13 * f };
            let order: Vec<View> = left.iter().map(|i| View { prompt: all[*i].1.to_string(), after: vec![After::File(files[*i].0.clone())], seed: seed + *i as u64 + 1000 * round, size: SIDE }).collect();
            let (drawn, cost) = engine::views(&order, &std::env::temp_dir().join("genga"), &mut |f, w| s.progress(part(f), if round == 0 { w } else { "Drawing some once more" }).is_ok())?;
            memory = memory.max(cost.memory);
            for (i, f) in left.iter().zip(&drawn) {
                let k = detail::kept(all[*i].0, &genga_gen::picture::read(f)?);
                if std::env::var_os("GENGA_KEEP_DRAWINGS").is_some() { eprintln!("drawing {i}, try {round}: {k:.2}") }
                if k > like[*i] {
                    like[*i] = k;
                    std::fs::rename(f, &files[*i].1).map_err(|e| Error::io(f, e))?;
                } else {
                    _ = std::fs::remove_file(f);
                }
            }
            left.retain(|i| like[*i] < 0.5);
            if left.is_empty() {
                break;
            }
        }
        if std::env::var_os("GENGA_KEEP_DRAWINGS").is_none() {
            new.iter().for_each(|i| _ = std::fs::remove_file(&files[*i].0));
        }
    }
    let mut old: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir).into_iter().flatten().flatten().filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
    old.sort();
    let own = |p: &PathBuf| files.iter().any(|f| f.1 == *p);
    old.iter().take(old.len().saturating_sub(KEPT)).filter(|f| !own(&f.1)).for_each(|f| _ = std::fs::remove_file(&f.1));
    Ok((files.into_iter().map(|f| f.1).collect(), memory))
}

/// Why this model gets none, if so.
fn reason(d: &Doc, material: &str) -> Option<String> {
    let t = &d.materials.get(material)?.node_tree;
    if t.surface().is_some_and(|x| x.1.kind == "GengaToon") {
        return Some("it is drawn in toon style, which lives from calm areas".into());
    }
    match t.main_shader().map(|n| t.nodes[&n].kind.to_string()).unwrap_or_default().as_str() {
        "ShaderNodeBsdfPrincipled" => None,
        _ => Some("its material has no Principled shader to put pictures on; asset.finish makes one".into()),
    }
}
/// One object on its way: what it is, how it is looked at, and what is asked for.
struct Job {
    object: String,
    t: Thing,
    maps: Maps,
    /// pixels per side, now and then
    had: u32,
    texture: u32,
    span: f32,
    /// its pieces share places of the texture
    shares: bool,
    plan: Plan,
    groups: Groups,
    known: Known,
    what: String,
    says: Vec<String>,
}
fn detail(s: &mut Session, p: DetailP) -> Result<Value> {
    let start = std::time::Instant::now();
    let object = s.target(p.object.as_deref())?;
    if s.doc.mesh_of(&object).map_err(|_| Error::invalid(format!("\"{object}\" is no mesh; give the model itself, not its skeleton")))?.face_count() == 0 {
        return Err(Error::invalid(format!("\"{object}\" has no faces")));
    }
    let amount = p.amount.unwrap_or(0.7);
    if !(0.0..=1.0).contains(&amount) {
        return Err(Error::invalid(format!("\"amount\" is {amount}; use 0 (nothing) to 1 (strong), 0.7 is usual")));
    }
    if let Some(n) = p.texture.filter(|n| !(256..=8192).contains(n)) {
        return Err(Error::invalid(format!("\"texture\" is {n}; use 256 to 8192 pixels, for example 4096")));
    }
    let views = p.views.unwrap_or(VIEWS);
    if !(1..=40).contains(&views) {
        return Err(Error::invalid(format!("\"views\" is {views}; use 1 to 40 close-ups")));
    }
    if amount == 0.0 {
        return Ok(json!({ "object": object, "changed": false, "why": "the amount is 0" }));
    }
    if !p.plan {
        engine::ready(genga_gen::setup::Pack::Views)?;
    }
    s.progress(0.01, "Looking at the model")?;
    let main = match prepare(s, &p, &object, views)? {
        Ok(j) => j,
        Err(why) => return Ok(json!({ "object": object, "changed": false, "why": why })),
    };
    // what a figure holds comes along: loading the picture model takes longer than drawing it
    let held = s.doc.object(&object)?.props.get("asset").and_then(|a| a["held"].as_str().map(String::from)).filter(|h| *h != object && s.doc.mesh_of(h).is_ok_and(|m| m.face_count() > 0));
    let mut jobs = vec![main];
    if let Some(h) = held {
        match prepare(s, &p, &h, views.div_ceil(3)) {
            Ok(Ok(j)) if j.t.material != jobs[0].t.material => jobs.push(j),
            Ok(_) => {}
            Err(e) if e.to_string() == "cancelled" => return Err(e),
            Err(e) => s.note(format!("\"{h}\" stays as it is: {e}")),
        }
    }
    if p.plan {
        let mut all = jobs.iter().map(|j| {
            let mut v = tell(j);
            v["changed"] = json!(false);
            v["words"] = json!(j.says);
            v
        });
        let mut v = all.next().unwrap();
        if let Some(h) = all.next() { v["held"] = h }
        return Ok(v);
    }

    let mut before = vec![];
    for j in &jobs {
        before.push(shoot(s, &j.t.doc, &j.plan.closes, j.span, (0.08, 0.12))?);
    }
    super::r#gen::free_card(s);
    let seed = p.seed.unwrap_or(7);
    let all: Vec<(&RgbaImage, &str)> = jobs.iter().zip(&before).flat_map(|(j, b)| b.iter().zip(j.says.iter().map(|w| &**w))).collect();
    let (drawn, memory) = draw(s, &all, seed)?;
    let (mut rest, mut out, mut from) = (&drawn[..], vec![], 0.8);
    for (j, before) in jobs.iter().zip(&before) {
        let (own, others) = rest.split_at(j.plan.closes.len());
        rest = others;
        let to = from + 0.2 * own.len() as f32 / drawn.len() as f32;
        out.push(finish(s, j, before, own, seed, amount, (from, to))?);
        from = to;
    }
    let mut v = out.remove(0);
    if let Some(h) = out.pop() { v["held"] = h }
    if memory > 0 { v["graphics_memory_mb"] = json!(memory) }
    v["seconds"] = json!(start.elapsed().as_secs_f32().round());
    Ok(v)
}
/// Look at an object and find the words for its close-ups; or the reason why it gets none.
fn prepare(s: &mut Session, p: &DetailP, object: &str, views: usize) -> Result<std::result::Result<Job, String>> {
    let mut t = gather(s, object)?;
    if let Some(why) = reason(&s.doc, &t.material) {
        return Ok(Err(why));
    }
    if s.doc.object(object)?.props.contains_key(DETAIL) {
        s.note(format!("\"{object}\" had fine detail already and now gets it twice; undo first when you want another try"));
    }
    let maps = read_maps(s, &t)?;

    // how fine the texture has to be
    let size = t.mesh.bounds.size();
    let span = size.length();
    let (mut area, mut unit) = (0f64, 0f64);
    for v in t.own.indices.iter() {
        let [a, b, c] = v.map(|v| t.own.positions[v as usize]);
        let [p, q, r] = v.map(|v| t.own.uvs[v as usize]);
        area += (b - a).cross(c - a).length() as f64 * 0.5;
        unit += (q - p).perp_dot(r - p).abs() as f64 * 0.5;
    }
    let pixel = |n: u32| ((area / unit.max(1e-9)).sqrt() / n as f64) as f32;
    let had = maps.color.width().max(maps.normal.width()).max(256);
    let texture = p.texture.unwrap_or_else(|| { let mut n = had; while n < 4096 && pixel(n) > span * COARSE { n *= 2 } n.min(had.max(4096)) });

    // the cameras: a figure is looked in the face first
    s.progress(0.05, "Planning the close-ups")?;
    let wide = (pixel(texture) * SIDE as f32).max(span * 0.35);
    let first: Vec<Close> = t.eyes.iter().map(|(m, d)| Close::on(*m - Vec3::Z * d * 0.3, 0.0, 0.0, (d * 6.0).min(wide))).collect();
    let plan = detail::plan(&t.mesh, &first, wide, views);
    if plan.closes.is_empty() {
        return Ok(Err("no close-up shows enough of it".into()));
    }

    // what it is and what it is made of
    let o = s.doc.object(object)?;
    let from = |k: &str| o.props.get(k).and_then(|v| v.as_str().map(String::from));
    let words = [p.words.clone(), o.props.get("asset").and_then(|a| a["words"].as_str().map(String::from))].into_iter().flatten().next().unwrap_or_default();
    let mut guess: Option<(String, String)> = super::asset::guess(&format!("{words} {object}")).map(|(w, k, _)| (w.to_string(), k.to_string()));
    let kind = from("asset_kind").or_else(|| t.objects.iter().filter_map(|n| s.doc.object(n).ok()?.props.get("asset_kind")?.as_str().map(String::from)).next());
    let last = stuff::words_of(object).pop().unwrap_or_default();
    if (guess.is_none() || last == "weapon") && let Ok(net) = genga_vision::Words::load() {
        s.progress(0.07, "Asking what it is")?;
        let e = s.eval();
        let body = genga_vision::views::Body::of(&s.doc, &e, Some(&t.objects));
        let kind = if last == "weapon" { Some("object".to_string()) } else { kind.clone() };
        guess = net.around(&body).ok().and_then(|w| w.into_iter().find(|w| w.sure > 0.35 && kind.as_ref().is_none_or(|k| k == w.kind))).map(|w| (w.word.to_string(), w.kind.to_string()));
    }
    // what a figure holds is called after it: "goblin hammer"
    let (kind, guess) = match super::asset::guess(&last).filter(|g| kind.is_none() && g.1 == "object").map(|g| g.0.to_string()).or_else(|| (last == "weapon").then(|| guess.as_ref().map_or(last.clone(), |g| g.0.clone()))) {
        Some(w) => (Some("object".to_string()), Some((w, "object".to_string()))),
        None => (kind, guess),
    };
    let kind = kind.or(guess.as_ref().map(|g| g.1.clone())).unwrap_or_else(|| "object".into());
    // "a small goblin warrior with ..." is a small goblin warrior
    let short: Vec<String> = stuff::words_of(&words).into_iter().skip_while(|w| ["a", "an", "the", "one"].contains(&&**w)).take_while(|w| !["with", "in", "on", "and", "who", "that", "wearing", "holding", "made", "of", "from", "style"].contains(&&**w)).collect();
    let what = if (1..=4).contains(&short.len()) && super::asset::guess(&short.join(" ")).is_some() { short.join(" ") } else { guess.map_or_else(|| "game model".to_string(), |g| g.0) };
    hat(&mut t, &kind, &what, &format!("{words} {}", match &p.materials { Some(Materials::Say(m)) => m.clone(), Some(Materials::Each(m)) => m.keys().cloned().collect::<Vec<_>>().join(" "), None => String::new() }));
    let (groups, known) = know(s, &t, &maps, &plan, &kind, &what, &words, p.materials.as_ref());
    let says: Vec<String> = plan.closes.iter().enumerate().map(|(i, c)| describe(&t, &known, &groups, c, i)).collect();
    let used = Layout::new(&t.own, 1024).tri.iter().filter(|t| **t != u32::MAX).count() as f64 / (1024.0 * 1024.0);
    Ok(Ok(Job { object: object.into(), shares: unit > used * 1.15, t, maps, had, texture, span, plan, groups, known, what, says }))
}
/// What it was taken for, and how it is looked at.
fn tell(j: &Job) -> Value {
    let (known, groups) = (&j.known, &j.groups);
    let total: f32 = known.shown.iter().flatten().flatten().sum::<f32>().max(1e-6);
    let list: Vec<Value> = known.named.iter().map(|n| {
        let mut by = vec![vec![0f32; groups.len()]; known.skins.len()];
        known.shown.iter().for_each(|v| n.cells.iter().for_each(|(p, g)| by[*p][*g] += v[*p][*g] / total));
        let (tint, share) = colors(&n.cells, &by, groups);
        json!({ "what": n.noun, "color": tint, "material": n.of.clone().unwrap_or_else(|| n.stuff.name.into()), "share": super::num(share), "told": n.of.is_some() })
    }).collect();
    json!({
        "object": j.object, "changed": true, "texture": j.texture, "texture_before": j.had, "close_ups": j.plan.closes.len(),
        "shown": super::num(j.plan.shown), "could_be_shown": super::num(j.plan.could), "taken_for": j.what, "materials": list,
    })
}
/// Bring what was drawn onto the object.
fn finish(s: &mut Session, j: &Job, before: &[RgbaImage], drawn: &[PathBuf], seed: u64, amount: f32, during: (f32, f32)) -> Result<Value> {
    let at = |f: f32| during.0 + (during.1 - during.0) * f;
    let t = &j.t;
    let (mut fine, mut left_out) = (vec![], 0);
    let metal = |tri: u32, group: usize| j.known.skins[t.part[tri as usize] as usize][group].finish.is_some_and(|f| f.1 > 0.3);
    for (i, (c, f)) in j.plan.closes.iter().zip(drawn).enumerate() {
        s.progress(at(0.4 * i as f32 / drawn.len() as f32), "Comparing the close-ups")?;
        let after = genga_gen::picture::read(f)?;
        if detail::kept(&before[i], &after) < 0.25 {
            left_out += 1;
            continue;
        }
        fine.push(detail::fine(&t.mesh, &j.maps.color, &j.groups, c, &before[i], &after, &metal));
    }
    s.progress(at(0.4), "Bringing the detail onto the model")?;
    let part: Vec<u8> = t.part.iter().zip(&t.is_own).filter(|(_, o)| **o).map(|(p, _)| *p).collect();
    let model = Model { mesh: &t.own, maps: &j.maps, free: &t.free, face: &t.face, part: &part, skins: &j.known.skins };
    let made = detail::bring(&model, &j.groups, &fine, j.texture, amount);
    drop(fine);
    if j.shares {
        s.note(format!("some places of \"{}\" share their part of the texture, so they show the same marks", j.object));
    }
    s.progress(at(0.75), "Writing the textures")?;
    let images = put_maps(s, t, made.maps)?;
    s.doc.object_mut(&j.object)?.props.insert(DETAIL.into(), json!({ "amount": amount, "seed": seed, "texture": j.texture }));

    // before and after, from the most telling sides
    let mut now = t.doc.clone();
    now.materials[&t.material] = s.doc.materials[&t.material].clone();
    now.images = s.doc.images.clone();
    let pick = j.plan.closes.len().min(4);
    let after = shoot(s, &now, &j.plan.closes[..pick], j.span, (at(0.85), at(1.0)))?;
    let small = |i: &RgbaImage| image::imageops::resize(i, 640, 640, image::imageops::FilterType::Triangle);
    let pics: Vec<(String, RgbaImage)> = before[..pick].iter().map(|i| ("before".to_string(), small(i))).chain(after.iter().map(|i| ("after".to_string(), small(i)))).collect();
    let mut v = tell(j);
    v["color_moved"] = json!(super::num(made.moved.iter().copied().fold(0.0, f32::max)));
    if left_out > 0 {
        v["left_out"] = json!(left_out);
        s.note(format!("{left_out} of {} drawings of \"{}\" showed something else and were left out; what only they showed has the grain of its neighbours. Another \"seed\" may do better", drawn.len(), j.object));
    }
    v["images"] = json!(images);
    v["picture"] = json!(store(&sheet(&pics, pick), None, "detail")?);
    Ok(v)
}
