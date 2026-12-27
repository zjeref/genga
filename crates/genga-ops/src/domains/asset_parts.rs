//! What makes a generated person live: [`face`] puts real eyes and a mouth into a head. The work itself is in
//! `genga_anime::person`.

use super::mesh::remake::{self, BakeOptions, Map};
use crate::{pictures::png, *};
use genga_anime::person;
use image::RgbaImage;
use genga_core::*;
use genga_geo::{decimate, repair, topo::Topo, uv};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) fn register(r: &mut Registry) {
    r.op("asset.join", join);
    r.op("asset.face", face);
    r.op("asset.hair", hair);
}

/// Give a stiff head a face that lives: eyeballs behind lids that close, a mouth that opens with teeth and a tongue, and 17 expressions.
///
/// For a model from a picture (asset.create, gen.model) that looks to -Y, a person or a creature with skin of any colour; eyes and mouth are found by their colours. When it is not sure where the eyes are, the face stays as it was and the answer has `changed: false` with the reason in `why`. Adds shape keys with the names of VRM: blink, blinkLeft, blinkRight, aa, ih, ou, ee, oh, happy, angry, sad, relaxed, surprised, lookUp, lookDown, lookLeft, lookRight. The eyeballs are in the vertex groups LeftEye and RightEye. Do it before asset.rig, which then makes bones for the eyes. The answer says where eyes and mouth are.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FaceP {
    /// the mesh with the head; default: the active object
    object: Option<String>,
    /// height in metres where the head begins; default: the bottom of a bust; of a whole figure the upper quarter or, when no face is found there, the upper 42 %
    from: Option<f32>,
    /// triangles in the end, about: the rest gets fewer to make room for eyes and mouth; default: as many as now
    faces: Option<usize>,
}
fn face(s: &mut Session, p: FaceP) -> Result<Value> {
    let name = s.target(p.object.as_deref())?;
    let m = s.doc.mesh_of(&name)?.clone();
    if m.face_count() == 0 {
        return Err(Error::invalid(format!("\"{name}\" has no faces")));
    }
    if m.shape_keys.iter().any(|k| person::KEYS.contains(&&*k.name)) {
        return Err(Error::invalid(format!("\"{name}\" has a face already; use asset.face on the model as it was before")));
    }
    // asset.join has left room; reducing now would tear its layout of the picture
    let room = s.doc.object(&name)?.props.contains_key(FREE);
    let faces = p.faces.unwrap_or(m.tri_count() + if room { person::EXTRA } else { 0 });
    if faces < 3000 {
        return Err(Error::invalid(format!("{faces} triangles are too few: eyes, lids and mouth alone need 1700; use \"faces\": 3000 or more, for example 6000 for a head")));
    }
    let to = s.matrix_world(&name)?;
    let mut pic = picture(s, &name)?;
    let b = Aabb::from_points(m.positions.iter().map(|p| to.transform_point3(*p)).collect::<Vec<_>>().iter());
    let size = b.size();
    // a goblin's head is a third of its height
    let froms = match p.from { Some(f) => vec![f], None if size.z > 2.5 * size.y => vec![b.max.z - 0.25 * size.z, b.max.z - 0.42 * size.z], None => vec![b.min.z] };
    // eyes in a wrong place are worse than a stiff face
    let mut marks = 0;
    let made = person::find_from(&person::Soup::new(&m, to), &pic, &froms).and_then(|(from, found)| {
        marks = person::clean(&m, to, &mut pic, &found, from);
        person::face(&m, to, &pic, from, Some(found), Some(faces)).map(|f| (from, f))
    });
    let (from, made) = match made {
        Ok(f) => f,
        Err(e) => return Ok(json!({ "object": name, "changed": false, "triangles": m.tri_count(), "shape_keys": 0, "why": format!("the face stays as it was: {e}") })),
    };
    let marks = if marks > 0 && repaint(s, &name, &pic)? { marks } else { 0 };
    if let Some(image) = image_on(s, &name, "Normal")? {
        let mut normal = image::load_from_memory(&s.doc.images[&image].packed).map_err(|e| Error::other(format!("the picture \"{image}\" cannot be read: {e}")))?.to_rgba8();
        person::calm(&m, to, &mut normal, &pic, &made.found, from);
        s.doc.image_mut(&image)?.packed = png(&normal).into();
    }
    let at = made.tile_slot;
    let mut mesh = made.mesh;
    let own = slots(s, &name)?;
    let free: Option<[Vec2; 2]> = s.doc.object(&name)?.props.get(FREE).and_then(|v| serde_json::from_value(v.clone()).ok());
    // one picture for all when a square was kept free, else a second material
    let first = own.first().cloned().flatten().filter(|_| own.len() == 1);
    let done = match (free, first) {
        (Some(free), Some(m)) => paint_into(s, &m, free, &made.tile, &made.rough)?,
        _ => false,
    };
    if let (true, Some([lo, hi])) = (done, free) {
        let mut uv = mesh.uv_maps[0].data.to_vec();
        for f in 0..mesh.face_material.len() {
            if mesh.face_material[f] as usize == at {
                mesh.face_range(f).for_each(|c| uv[c] = lo + uv[c] * (hi - lo));
            }
        }
        mesh.uv_maps[0].data = uv.into();
        mesh.face_material = vec![0; mesh.face_material.len()].into();
        s.doc.object_mut(&name)?.props.shift_remove(FREE);
    } else {
        let image = s.doc.add_image(&format!("{name} Eyes"), Image { packed: png(&made.tile).into(), ..Default::default() });
        let mut tree = NodeTree::principled();
        let shader = tree.main_shader().ok_or_else(|| Error::other("no shader"))?;
        let rough = s.doc.add_image(&format!("{name} Eyes roughness"), Image { packed: png(&made.rough).into(), colorspace: ColorSpace::NonColor, ..Default::default() });
        for (image, to) in [(image, "Base Color"), (rough, "Roughness")] {
            let mut t = Node::new("ShaderNodeTexImage")?;
            t.set_prop("image", &json!(image))?;
            let t = tree.add(t);
            tree.link(&t, "Color", &shader, to)?;
        }
        tree.arrange();
        let look = s.doc.add_material(&format!("{name} Eyes"), Material { node_tree: tree, ..Default::default() });
        mesh.materials.resize(at + 1, None);
        mesh.materials[at] = Some(look);
    }
    let keys = mesh.shape_keys.len() - 1;
    let old = m.tri_count();
    *s.doc.mesh_of_mut(&name)? = mesh;
    let o = s.doc.object_mut(&name)?;
    if o.materials.len() > at {
        o.materials[at] = None;
    }
    o.shape_keys.clear();
    let back = to.inverse();
    let put = |v: Vec3| json!(back.transform_point3(v).to_array());
    let joints: serde_json::Map<String, Value> = ["LeftEye", "RightEye"].iter().zip(&made.eyes).map(|(n, (c, r, d))| ((*n).into(), json!({ "head": put(*c), "tail": put(*c + *d * *r) }))).collect();
    let all = o.props.entry("joints").or_insert_with(|| json!({}));
    if let Some(a) = all.as_object_mut() {
        a.extend(joints);
    }
    let f = &made.found;
    let place = |p: Vec2| json!([super::num(p.x), super::num(p.y)]);
    Ok(json!({
        "object": name, "changed": true, "triangles": made.triangles, "added": made.triangles as i64 - old as i64, "shape_keys": keys, "marks_cleaned": marks,
        "eyes": f.eyes.iter().map(|e| json!({ "center": place(e.center()), "width": super::num(e.width()), "iris": place(e.iris) })).collect::<Vec<_>>(),
        "mouth": [place(f.mouth[0]), place(f.mouth[f.mouth.len() - 1])],
    }))
}

/// side of the square that asset.join keeps free, as part of the picture, and the property that says where it lies
const ROOM: f32 = 0.19;
const FREE: &str = "free_uv";
/// Paints a small picture into a square of the pictures of a material: `colors` and `rough` go there, the other
/// maps get plain values. False when the material has no such pictures.
fn paint_into(s: &mut Session, material: &str, at: [Vec2; 2], colors: &RgbaImage, rough: &RgbaImage) -> Result<bool> {
    let tree = s.doc.materials.get(material).ok_or_else(|| Error::other("no material"))?.node_tree.clone();
    let mut maps = vec![];
    for n in tree.nodes.values().filter(|n| n.kind == "ShaderNodeTexImage") {
        let Some(image) = n.props.get("image").and_then(|v| v.as_str().map(String::from)) else { continue };
        let map = [Map::Color, Map::Roughness, Map::Metallic, Map::Normal].into_iter().find(|m| m.name() == n.label);
        let Some(map) = map else { return Ok(false) };
        maps.push((map, image));
    }
    if !maps.iter().any(|m| m.0 == Map::Color) {
        return Ok(false);
    }
    for (map, name) in maps {
        let image = s.doc.images.get(&name).ok_or_else(|| Error::not_found("image", &name, s.doc.images.keys().map(|k| &**k)))?;
        let mut pic = image::load_from_memory(&image.packed).map_err(|e| Error::other(format!("the picture \"{name}\" cannot be read: {e}")))?.to_rgba8();
        let (w, h) = (pic.width() as f32, pic.height() as f32);
        let (x0, x1) = ((at[0].x * w).floor().max(0.0) as u32, (at[1].x * w).ceil().min(w) as u32);
        let (y0, y1) = (((1.0 - at[1].y) * h).floor().max(0.0) as u32, ((1.0 - at[0].y) * h).ceil().min(h) as u32);
        let size = vec2((at[1].x - at[0].x) * w, (at[1].y - at[0].y) * h);
        for y in y0..y1 {
            for x in x0..x1 {
                let q = ((vec2(x as f32 + 0.5, y as f32 + 0.5) - vec2(at[0].x * w, (1.0 - at[1].y) * h)) / size).clamp(Vec2::ZERO, Vec2::splat(0.9999));
                let from = |i: &RgbaImage| area(i, q, vec2(i.width() as f32, i.height() as f32) / size);
                pic.put_pixel(x, y, match map {
                    Map::Color => from(colors),
                    Map::Roughness => from(rough),
                    Map::Normal => image::Rgba([128, 128, 255, 255]),
                    _ => image::Rgba([0, 0, 0, 255]),
                });
            }
        }
        s.doc.image_mut(&name)?.packed = png(&pic).into();
    }
    Ok(true)
}
/// The mean of a picture around a place (0..1), over a box of so many pixels.
fn area(i: &RgbaImage, q: Vec2, size: Vec2) -> image::Rgba<u8> {
    let (w, h) = (i.width() as f32, i.height() as f32);
    let (c, half) = (q * vec2(w, h), (size * 0.5).max(Vec2::splat(0.5)));
    let (mut sum, mut all) = (Vec4::ZERO, 0.0);
    for y in (c.y - half.y).max(0.0) as u32..=((c.y + half.y).min(h - 1.0) as u32) {
        for x in (c.x - half.x).max(0.0) as u32..=((c.x + half.x).min(w - 1.0) as u32) {
            let k = ((c.x + half.x).min(x as f32 + 1.0) - (c.x - half.x).max(x as f32)).max(0.0) * ((c.y + half.y).min(y as f32 + 1.0) - (c.y - half.y).max(y as f32)).max(0.0);
            sum += Vec4::from(i.get_pixel(x, y).0.map(|v| v as f32)) * k;
            all += k;
        }
    }
    image::Rgba((sum / f32::max(all, 1e-6)).to_array().map(|v| v.round() as u8))
}
/// The materials in the slots of an object.
fn slots(s: &Session, name: &str) -> Result<Vec<Option<String>>> {
    let m = s.doc.mesh_of(name)?;
    let own = &s.doc.object(name)?.materials;
    let n = m.materials.len().max(own.len()).max(m.face_material.iter().map(|f| *f as usize + 1).max().unwrap_or(1));
    Ok((0..n).map(|i| own.get(i).cloned().flatten().or_else(|| m.materials.get(i).cloned().flatten())).collect())
}
/// Puts a changed picture back where the colours of a model come from. False when they are more than one plain picture.
fn repaint(s: &mut Session, name: &str, pic: &RgbaImage) -> Result<bool> {
    let Some(image) = image_on(s, name, "Base Color")? else { return Ok(false) };
    let same = s.doc.images.get(&image).and_then(|i| image::load_from_memory(&i.packed).ok()).is_some_and(|i| (i.width(), i.height()) == pic.dimensions());
    if same {
        s.doc.image_mut(&image)?.packed = png(pic).into();
    }
    Ok(same)
}
/// The picture that hangs on a socket of the shader of the first material, a normal map with its own node between.
fn image_on(s: &Session, name: &str, socket: &str) -> Result<Option<String>> {
    let Some(m) = slots(s, name)?.into_iter().flatten().next() else { return Ok(None) };
    Ok(s.doc.materials.get(&m).and_then(|m| {
        let t = &m.node_tree;
        let from = |to: &str, socket: &str| { let l = t.input_link(to, socket)?; Some((&l.from_node, t.nodes.get(&l.from_node)?)) };
        let (id, n) = from(&t.main_shader()?, socket)?;
        let n = if n.kind == "ShaderNodeNormalMap" { from(id, "Color")?.1 } else { n };
        (n.kind == "ShaderNodeTexImage").then(|| n.props.get("image")?.as_str().map(String::from))?
    }).filter(|i| s.doc.images.contains_key(i)))
}
/// A material with one picture, for a part that has none.
fn painted(s: &mut Session, name: &str, pic: &RgbaImage) -> Result<(String, String)> {
    let image = s.doc.add_image(name, Image { packed: png(pic).into(), ..Default::default() });
    let mut tree = NodeTree::principled();
    let shader = tree.main_shader().ok_or_else(|| Error::other("no shader"))?;
    tree.nodes[&shader].set_input("Roughness", &json!(0.55))?;
    let mut t = Node::new("ShaderNodeTexImage")?;
    t.set_prop("image", &json!(image))?;
    let t = tree.add(t);
    tree.link(&t, "Color", &shader, "Base Color")?;
    Ok((s.doc.add_material(name, Material { node_tree: tree, ..Default::default() }), image))
}
/// The colours painted on a model.
fn picture(s: &Session, name: &str) -> Result<RgbaImage> {
    slots(s, name)?.into_iter().flatten().find_map(|n| genga_io::paint::paint(&s.doc, &n, 2048).picture).ok_or_else(|| Error::invalid(format!("\"{name}\" has no picture on it, so nothing can be recognised; this is for models with a painted texture (asset.create, gen.model)")))
}

/// Where the pictures of these materials show metal.
fn metal(s: &Session, slots: &[Option<String>]) -> impl Fn(u32, Vec2) -> bool + use<> {
    let maps: Vec<_> = slots.iter().map(|m| m.as_ref().map(|m| genga_io::paint::level(&s.doc, m, "Metallic", 1024))).collect();
    move |mat, uv| maps.get(mat as usize).and_then(|m| m.as_ref()).is_some_and(|m| m.at(uv) > 0.15)
}

/// Put a finer head, made alone, on a body, and hands with five fingers and bones into its sleeves.
///
/// For models from pictures (asset.create, gen.model), where face and hands of a whole figure come out coarse. Both look to -Y and show the same person; the head may have any size and place, it is fitted by its colours and outline. The old head is cut off along the edge of the clothes, which is turned in so that no gap shows when the head moves. Bare hands are replaced by built ones in the colour of the skin, with the vertex groups LeftHand, LeftIndexProximal and so on; gloves, paws, claws and the hands of a creature with green or blue skin stay. What the generator painted of a hand on the trousers beside it goes. The result is the body object: one mesh, one material, one set of pictures, of which the head gets 40%; the head object is gone. Next: asset.face, asset.rig.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct JoinP {
    /// the whole figure
    body: String,
    /// the head with its neck as a model of its own; without it only the hands are done
    head: Option<String>,
    /// replace bare hands (default true)
    hands: Option<bool>,
    /// triangles of the whole in the end, at most; the head gets 40% of them (default 15000)
    faces: Option<usize>,
    /// pixels per side of the new pictures (default 2048)
    size: Option<u32>,
}
fn join(s: &mut Session, p: JoinP) -> Result<Value> {
    let body = s.target(Some(&p.body))?;
    let head = p.head.as_deref().map(|h| s.target(Some(h))).transpose()?;
    if head.as_ref() == Some(&body) {
        return Err(Error::invalid("\"body\" and \"head\" are the same object; make the head as a second model"));
    }
    let hands = p.hands.unwrap_or(true);
    if head.is_none() && !hands {
        return Err(Error::invalid("nothing to do: give \"head\", the object with the finer head, or leave \"hands\" on"));
    }
    let faces = p.faces.unwrap_or(15000);
    if !(1000..=500_000).contains(&faces) {
        return Err(Error::invalid(format!("\"faces\" is {faces}; use 1000 to 500000, for example 15000")));
    }
    let size = p.size.unwrap_or(2048);
    if !(64..=8192).contains(&size) {
        return Err(Error::invalid(format!("\"size\" is {size}; a texture has 64 to 8192 pixels per side, for example 2048")));
    }
    let of = |s: &mut Session, n: &str| -> Result<_> { Ok((s.doc.mesh_of(n)?.clone(), s.matrix_world(n)?, picture(s, n)?, slots(s, n)?)) };
    let b = of(s, &body)?;
    let h = head.as_deref().map(|h| of(s, h)).transpose()?;
    s.progress(0.05, "Fitting the parts")?;
    let mut told = json!({});
    let mut skin = None;
    let mut neck = None;
    let mut seam: Option<(person::Seam, u32)> = None;
    let mut trunk = person::Soup::new(&repair::drop_hidden(&b.0).0, b.1);
    // (as it looks, as it goes in, share: how much more of the picture than its size)
    let mut parts: Vec<(person::Soup, person::Soup, f32)> = vec![];
    let mut mats = b.3.clone();
    let mut first = vec![];
    let mut spare = vec![];
    if let Some(h) = &h {
        let made = person::neck((&b.0, b.1, &b.2), (&h.0, h.1, &h.2), &metal(s, &h.3))?;
        if made.alike < 0.6 {
            s.note(format!("the head and the body look alike only to {:.0}%; do both show the same person from the front?", made.alike * 100.0));
        }
        let n = super::num;
        told["head"] = json!({ "scale": n(made.scale), "location": made.place.to_array().map(n), "alike": n(made.alike), "chin": n(made.chin) });
        // measured: 0 and up to 0.03 where all is well; a beard has 0.15 and more
        let doubt = if made.twice > 0.04 { Some("parts of the old head show beside the new one") } else if made.lost > 0.08 { Some("what hangs down below the chin (a beard, plaits) was cut off with the old head, and the new one has none") } else { None };
        if let Some(d) = doubt {
            told["doubt"] = json!(d);
            s.note(format!("{d}; look at it, and give a picture of the head that shows all of it"));
        }
        // the hair behind the ears, which the picture of the head did not show
        let own = person::Soup { f: made.head.f.iter().filter(|f| made.under.as_ref().is_none_or(|u| f.mat != u.0)).copied().collect(), ..made.head.clone() };
        let mut pic = h.2.clone();
        if person::dye(&own, &mut pic, (&trunk, &b.2), made.chin, own.p.iter().map(|p| p.z).fold(f32::MIN, f32::max) - made.chin) && repaint(s, head.as_deref().unwrap_or_default(), &pic)? {
            told["hair"] = json!("the back of the head got the colour of the hair in front");
        }
        skin = made.skin;
        trunk = made.body;
        first.push(mats.len() as u32);
        mats.extend(h.3.iter().cloned());
        if let Some((slot, pic)) = &made.under {
            let (m, image) = painted(s, &format!("{body} neck"), pic)?;
            let at = b.3.len() + *slot as usize;
            mats.resize(mats.len().max(at + 1), None);
            mats[at] = Some(m.clone());
            seam = made.seam.map(|s| (s, at as u32));
            spare.push((m, image));
        }
        let (mut zone, top) = (Vec3::ZERO.with_z(made.chin), made.head.p.iter().map(|p| p.z).fold(made.chin, f32::max));
        let over: Vec<Vec3> = made.head.p.iter().copied().filter(|p| p.z > made.chin).collect();
        (zone.x, zone.y) = { let b = Aabb::from_points(over.iter()); ((b.min.x + b.max.x) * 0.5, (b.min.y + b.max.y) * 0.5) };
        neck = Some((zone, top - made.chin));
        parts.push((made.head.clone(), made.head, 0.0));
    }
    let mut joints = serde_json::Map::new();
    if hands {
        let b = Aabb::from_points(trunk.p.iter());
        let found = skin.or_else(|| person::find(&person::View::new(&trunk, &picture(s, &body).ok()?, b.max.z - 0.17 * b.size().z, 420)).ok().map(|f| f.skin)).filter(|s| s.y > 3.0);
        let mut pic = picture(s, &body)?;
        let mut wrists: Vec<Vec3> = vec![];
        match found {
            None => s.note("no face with human skin was found, so the hands of the model stay as they are"),
            Some(skin) => for right in [false, true] {
                let side = if right { "right" } else { "left" };
                match person::hand(&mut trunk, &pic, right, skin) {
                    Err(e) => s.note(format!("{e}; the {side} hand of the model stays")),
                    Ok(None) => s.note(format!("no bare {side} hand was found, so the hand of the model stays")),
                    Ok(Some(mut h)) => {
                        let (m, image) = painted(s, &format!("{body} {side} hand"), &h.pic)?;
                        first.push(mats.len() as u32);
                        mats.push(Some(m.clone()));
                        spare.push((m, image));
                        let mut m = h.low.mesh(Affine3A::IDENTITY)?;
                        let mut uv = vec![Vec2::ZERO; m.corner_verts.len()];
                        uv::project_smart(&Topo::new(&m), &mut uv, None, 1.15, Vec3::ONE);
                        m.uv_maps[0].data = uv.into();
                        h.low = person::Soup::new(&m, Affine3A::IDENTITY);
                        parts.push((h.look, h.low, 1.7));
                        wrists.extend(h.joints.first().map(|j| j.1));
                        joints.extend(h.joints.into_iter().map(|(n, a, b)| (n, json!([a, b]))));
                        told[side] = json!({ "hand": "built", "size": super::num(h.wide) });
                    }
                }
            },
        }
        let mut patches = person::stray(&trunk, &mut pic, &wrists)?;
        if let (Some(skin), Some((mid, size))) = (found, neck) {
            patches += person::spill(&trunk, &mut pic, skin, mid, size)?;
        }
        if patches > 0 && repaint(s, &body, &pic)? {
            told["patches_repainted"] = json!(patches);
        }
    }
    if parts.is_empty() {
        return Err(Error::invalid(format!("\"{body}\" has no bare hands to replace and no \"head\" was given, so nothing was changed")));
    }
    let back = b.1.inverse();
    // the finer head may be taller: the figure keeps its height
    let high = |s: &[Vec3]| Aabb::from_points(s.iter());
    let was = { let m = &b.0; high(&m.positions.iter().map(|p| b.1.transform_point3(*p)).collect::<Vec<_>>()) };
    let now = parts.iter().map(|p| high(&p.0.p).max.z).fold(high(&trunk.p).max.z, f32::max);
    let k = (was.max.z - was.min.z) / (now - was.min.z).max(1e-6);
    if (0.8..1.25).contains(&k) {
        let foot = b.1.translation.with_z(was.min.z);
        let fit = |p: &mut Vec3| *p = Vec3::from(foot) + (*p - Vec3::from(foot)) * k;
        trunk.p.iter_mut().for_each(fit);
        parts.iter_mut().for_each(|(a, b, _)| { a.p.iter_mut().for_each(fit); b.p.iter_mut().for_each(fit) });
        seam.iter_mut().for_each(|s| s.0.each(fit));
        for j in joints.values_mut().filter_map(|v| v.as_array_mut()).flatten() {
            let Ok(mut p) = serde_json::from_value::<Vec3>(j.clone()) else { continue };
            fit(&mut p);
            *j = json!(p);
        }
    }
    let put = |s: &mut Session, m: Mesh| -> Result<()> {
        *s.doc.mesh_of_mut(&body)? = m;
        let o = s.doc.object_mut(&body)?;
        o.materials.clear();
        o.shape_keys.clear();
        o.modifiers.clear();
        Ok(())
    };
    // what it looks like now, with the old pictures
    let mut both = trunk.clone();
    parts.iter().zip(&first).for_each(|(p, m)| both.append(&p.0, *m));
    seam.iter().for_each(|(s, m)| { s.sew(&mut both, *m, 4); });
    let mut mesh = both.mesh(back)?;
    mesh.materials = mats.clone();
    put(s, mesh)?;
    let look = remake::look_of(s, std::slice::from_ref(&body))?;
    // fewer faces, more of them for the head
    s.progress(0.2, "Reducing faces")?;
    let less = |soup: &person::Soup, n: usize| -> Result<person::Soup> {
        if n >= soup.f.len() {
            return Ok(soup.clone());
        }
        let m = decimate::collapse(&soup.mesh(Affine3A::IDENTITY)?, n as f32 / soup.f.len() as f32);
        Ok(person::Soup::new(&m, Affine3A::IDENTITY))
    };
    // what is hidden now that the parts are together costs faces and picture; a rim along every edge stays
    let mut all = trunk.clone();
    parts.iter().for_each(|p| all.append(&p.1, 0));
    let ends: std::collections::HashSet<u32> = seam.iter().flat_map(|(s, _)| s.ends(&all)).collect();
    seam.iter().for_each(|(s, _)| { s.sew(&mut all, 0, 2); });
    let mut hidden = repair::unseen(&all.mesh(Affine3A::IDENTITY)?).into_iter().zip(&all.f).map(|(h, f)| h && !f.v.iter().any(|v| ends.contains(v)));
    for p in std::iter::once(&mut trunk).chain(parts.iter_mut().map(|p| &mut p.1)) {
        p.f.retain(|_| !hidden.next().unwrap_or(false));
    }
    // room for eyes and mouth
    let faces = if h.is_some() { faces.saturating_sub(person::EXTRA).max(faces / 2) } else { faces };
    let mut left = faces;
    for p in parts.iter_mut().filter(|p| p.2 > 0.0) {
        p.1 = less(&p.1, faces * 6 / 100)?;
        left -= p.1.f.len();
    }
    for p in parts.iter_mut().filter(|p| p.2 == 0.0) {
        p.1 = less(&p.1, (faces * 2 / 5).max(left.saturating_sub(trunk.f.len())))?;
        left -= p.1.f.len();
    }
    let mut low = less(&trunk, left)?;
    let mut ends = vec![(low.f.len(), 1.0)];
    for p in &parts {
        low.append(&p.1, 0);
        ends.push((low.f.len(), p.2));
    }
    // the skin between them
    if let Some((band, _)) = &seam {
        if band.sew(&mut low, 0, 1) {
            ends.push((low.f.len(), 1.0));
            told["sewn"] = json!(true);
        } else {
            s.note("the neck could not be sewn to the chest, so a thin gap may show there; try more \"faces\"");
        }
    }
    low.f.iter_mut().for_each(|f| f.mat = 0);
    // a square is kept free in the picture, asset.face paints eyes and mouth there
    let room = h.is_some();
    let mut held = low.clone();
    if room {
        let v = [Vec3::ZERO, Vec3::X, vec3(1.0, 1.0, 0.0), Vec3::Y].map(|p| held.vert(p * 0.1, vec![]));
        held.f.extend([[0, 1, 2], [0, 2, 3]].map(|t| person::Tri { v: t.map(|k: usize| v[k]), uv: t.map(|k| [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y][k]), mat: 0 }));
    }
    let held = held.mesh(back)?;
    let mut mesh = low.mesh(back)?;
    let mut uvs = held.uv_maps[0].data.to_vec();
    let packed = {
        let t = Topo::new(&held);
        // the old layout is in shreds after cutting and reducing, and the picture is new anyway
        uv::project_smart(&t, &mut uvs, None, 1.15, Vec3::ONE);
        let area = |r: std::ops::Range<usize>| r.map(|f| { let [a, b, c] = low.f[f].v.map(|v| low.p[v as usize]); (b - a).cross(c - a).length() }).sum::<f32>().max(1e-9);
        let rest: f32 = (0..ends.len()).filter(|i| ends[*i].1 > 0.0).map(|i| area(if i == 0 { 0 } else { ends[i - 1].0 }..ends[i].0) * ends[i].1 * ends[i].1).sum();
        for i in 1..ends.len() {
            let r = ends[i - 1].0..ends[i].0;
            let k = if ends[i].1 > 0.0 { ends[i].1 } else { (0.4 / 0.6 * rest / area(r.clone())).sqrt() };
            uvs[r.start * 3..r.end * 3].iter_mut().for_each(|u| *u *= k);
        }
        if room {
            let n = low.f.len() * 3;
            let all: f32 = uvs[..n].chunks(3).map(|t| (t[1] - t[0]).perp_dot(t[2] - t[0]).abs() * 0.5).sum();
            let old = uvs[n..].iter().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |b, u| (b.0.min(*u), b.1.max(*u)));
            // the pieces fill about 70% of the picture
            let side = ROOM * (all / 0.70).sqrt();
            uvs[n..].iter_mut().for_each(|u| *u = (*u - old.0) / (old.1 - old.0) * side);
        }
        uv::pack(&t, &mut uvs, None, &uv::Pack { margin: 4.0 / size as f32, ..Default::default() })
    };
    let free = uvs.split_off(low.f.len() * 3).into_iter().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |b, u| (b.0.min(u), b.1.max(u)));
    mesh.uv_maps[0].data = uvs.into();
    let triangles = mesh.tri_count();
    put(s, mesh)?;
    let target = remake::look_of(s, std::slice::from_ref(&body))?.mesh;
    let tall = target.bounds.size().z;
    let doc = s.doc.clone();
    let baked = remake::bake(s, &doc, &look, &target, &BakeOptions { maps: Map::LOOK.to_vec(), size, reach: tall * 0.006, far: tall * 0.1, rays: 16, during: (0.25, 0.95) })?;
    let missed = baked.missed;
    let (material, _) = remake::dress(s, &body, baked)?;
    s.doc.mesh_of_mut(&body)?.materials = vec![Some(material.clone())];
    if !joints.is_empty() {
        let put = |v: &Value| -> Option<Value> { let v: Vec3 = serde_json::from_value(v.clone()).ok()?; Some(json!(back.transform_point3(v).to_array())) };
        let new: serde_json::Map<String, Value> = joints.iter().filter_map(|(n, v)| Some((n.clone(), json!({ "head": put(&v[0])?, "tail": put(&v[1])? })))).collect();
        if let Some(a) = s.doc.object_mut(&body)?.props.entry("joints").or_insert_with(|| json!({})).as_object_mut() {
            a.extend(new);
        }
    }
    if room {
        s.doc.object_mut(&body)?.props.insert(FREE.into(), json!([free.0, free.1]));
    }
    for (m, i) in spare {
        s.doc.materials.shift_remove(&m);
        s.doc.images.shift_remove(&i);
    }
    if let Some(h) = &head {
        s.sub("object.delete", json!({ "objects": h }))?;
    }
    told["object"] = json!(body);
    told["triangles"] = json!(triangles);
    told["material"] = json!(material);
    told["texture_fill"] = super::num(packed.fill as f32);
    told["not_found"] = super::num(missed);
    Ok(told)
}

/// Let long hair swing: pony tail, plaits, long strands of a figure with a skeleton get bones and spring chains.
///
/// After asset.rig. What hangs free of the head in the colour of the hair is found by itself (helmets, hats and hair that has grown together with the clothes stay stiff); each tail gets a chain of bones under Head that lags behind the movement, stays out of neck, chest and arms, and is exported with the figure (Godot: SpringBoneSimulator3D). Short hair stays with the head. The answer lists the chains.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HairP {
    /// the mesh of the figure; default: the active object
    object: Option<String>,
    /// bones per tail, 1 to 8 (default 3)
    bones: Option<usize>,
    /// how strongly it keeps its form: 0.3 long and loose, 2 firm (default 0.9)
    stiffness: Option<f32>,
}
fn hair(s: &mut Session, p: HairP) -> Result<Value> {
    let name = s.target(p.object.as_deref())?;
    let bones = p.bones.unwrap_or(3);
    if !(1..=8).contains(&bones) {
        return Err(Error::invalid(format!("\"bones\" is {bones}; use 1 to 8 per tail, for example 3")));
    }
    let m = s.doc.mesh_of(&name)?.clone();
    let (to, pic) = (s.matrix_world(&name)?, picture(s, &name)?);
    let o = s.doc.object(&name)?.clone();
    let rig = o.modifiers.iter().find_map(|x| match &x.kind { ModifierKind::Armature { object, .. } => object.clone(), _ => None }).ok_or_else(|| Error::invalid(format!("\"{name}\" has no skeleton yet; call asset.rig first")))?;
    let ObjectData::Armature(data) = s.doc.object(&rig)?.data.clone() else { return Err(Error::invalid(format!("\"{rig}\" is no skeleton"))) };
    let place = s.matrix_world(&rig)?;
    let arm = s.doc.armatures[&data].clone();
    let bone = |n: &str| arm.bones.get(n).map(|b| place.transform_point3(b.head)).ok_or_else(|| Error::invalid(format!("the skeleton has no bone \"{n}\"; hair needs a skeleton from asset.rig with a head, and eyes from asset.face")));
    bone("Head")?;
    let eyes = [bone("LeftEye")?, bone("RightEye")?];
    if arm.bones.contains_key("Hair1_1") {
        return Err(Error::invalid(format!("\"{name}\" has bones in its hair already")));
    }
    let tails = person::tails(&m, to, &pic, eyes, &metal(s, &slots(s, &name)?), bones);
    if tails.is_empty() {
        s.note("no hair hangs free of the head, so nothing was added");
        return Ok(json!({ "object": name, "chains": [] }));
    }
    let back = place.inverse();
    let mut mesh = (*m).clone();
    let mut rows = mesh.deform.to_rows(mesh.vert_count());
    let head = mesh.vertex_groups.iter().position(|g| g == "Head").unwrap_or_else(|| { mesh.vertex_groups.push("Head".into()); mesh.vertex_groups.len() - 1 }) as u32;
    let mut chains = vec![];
    for (k, t) in tails.iter().enumerate() {
        let first = mesh.vertex_groups.len() as u32;
        let mut last = "Head".to_string();
        for (i, w) in t.points.windows(2).enumerate() {
            let n = format!("Hair{}_{}", k + 1, i + 1);
            let mut b = Bone { parent: Some(last), head: back.transform_point3(w[0]), tail: back.transform_point3(w[1]), use_connect: i > 0, ..Default::default() };
            b.roll = b.roll_for_z(Vec3::NEG_Y);
            s.doc.armature_mut(&data)?.bones.insert(n.clone(), b);
            mesh.vertex_groups.push(n.clone());
            last = n;
        }
        for (v, along) in &t.verts {
            // half way between two bones both hold it
            let x = (along * bones as f32 - 0.5).clamp(0.0, bones as f32 - 1.0);
            let (i, f) = ((x as usize).min(bones - 1), smoothstep(0.15, 0.85, x.fract()));
            let own = smoothstep(0.0, 0.6 / bones as f32, *along);
            let mut w = vec![VertWeight { group: head, weight: 1.0 - own }, VertWeight { group: first + i as u32, weight: own * (1.0 - f) }];
            if i + 1 < bones {
                w.push(VertWeight { group: first + i as u32 + 1, weight: own * f });
            }
            w.retain(|w| w.weight > 0.002);
            let sum: f32 = w.iter().map(|w| w.weight).sum();
            w.iter_mut().for_each(|w| w.weight /= sum);
            rows[*v as usize] = w;
        }
        let long: f32 = t.points.windows(2).map(|w| w[0].distance(w[1])).sum();
        chains.push(json!({ "bones": format!("Hair{}_1..{bones}", k + 1), "length": super::num(long), "vertices": t.verts.len(), "radius": super::num(t.radius) }));
    }
    mesh.deform = Deform::from_rows(&rows);
    *s.doc.mesh_of_mut(&name)? = mesh;
    let roots: Vec<String> = (1..=tails.len()).map(|k| format!("Hair{k}_1")).collect();
    s.sub("spring.add", json!({ "armature": rig, "bones": roots, "stiffness": p.stiffness.unwrap_or(0.9), "drag": 0.42, "gravity": 0.18 }))?;
    Ok(json!({ "object": name, "armature": rig, "chains": chains }))
}
#[cfg(test)]
mod tests {
    use super::*;
    /// A head without a sure pair of eyes keeps its mesh and its picture, and the answer says so.
    #[test]
    fn a_face_that_is_not_sure_stays_as_it_was() {
        let mut s = Session::new();
        let plain = RgbaImage::from_pixel(64, 64, image::Rgba([236, 196, 176, 255]));
        let image = s.doc.add_image("Skin", Image { packed: png(&plain).into(), ..Default::default() });
        s.call("object.add", json!({ "type": "sphere", "name": "Head", "size": 0.2, "params": { "segments": 64, "rings": 40 } })).unwrap();
        s.call("material.add", json!({ "name": "Skin", "objects": "Head" })).unwrap();
        s.call("material.texture", json!({ "material": "Skin", "image": image })).unwrap();
        let before = s.doc.mesh_of("Head").unwrap().clone();
        let r = s.call("asset.face", json!({ "object": "Head" })).unwrap().result;
        assert_eq!((&r["changed"], &r["shape_keys"]), (&json!(false), &json!(0)));
        assert!(r["why"].as_str().unwrap().contains("eyes"), "{r}");
        let after = s.doc.mesh_of("Head").unwrap();
        assert!(after.positions == before.positions && after.shape_keys.is_empty() && after.tri_count() == before.tri_count());
    }
}
