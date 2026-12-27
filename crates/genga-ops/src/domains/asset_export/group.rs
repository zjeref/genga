//! Several things that stand together: a scene for each kind of thing, and one that places all of them.

use super::*;
use crate::domains::nature::{self, GROUND, WISH, grew};

/// `objects` or `collection` of asset.export. None: it is about one thing.
pub fn several(s: &mut Session, p: &ExportAsset) -> Result<Option<Value>> {
    let names = match (&p.objects, &p.collection) {
        (None, None) => return Ok(None),
        (Some(_), Some(_)) => return Err(Error::invalid("pass \"objects\" or \"collection\", not both")),
        (Some(o), _) => s.targets(Some(o))?,
        (_, Some(c)) => {
            if !s.doc.collections.contains_key(c) { return Err(Error::not_found("collection", c, s.doc.collections.keys().map(|k| &**k))) }
            s.doc.collection_objects(c)
        }
    };
    if p.object.is_some() { return Err(Error::invalid("\"object\" is for one thing, \"objects\" for several that stand together; pass only one of them")) }
    if p.engine.is_some_and(|e| e != Engine::Godot) || p.formats.is_some() { return Err(Error::invalid("the scene that places several things is for Godot; for another engine call asset.export once for each thing, with \"object\"")) }
    if p.moves.is_some() || p.kind.is_some() { return Err(Error::invalid("\"moves\" and \"kind\" are about one thing; export that one by itself with \"object\"")) }
    let mut more = json!({});
    if let Some(v) = p.collision { more["collision"] = json!(v) }
    if let Some(v) = p.loose { more["loose"] = json!(v) }
    if let Some(v) = p.shading { more["shading"] = json!(v) }
    together(s, &p.path, p.name.as_deref(), names, &more, p.preview.unwrap_or(true)).map(Some)
}

/// `more`: what every asset.export gets beside its object. The document stays as it is.
pub(crate) fn together(s: &mut Session, path: &str, name: Option<&str>, names: Vec<String>, more: &Value, picture: bool) -> Result<Value> {
    let folder = PathBuf::from(path);
    let title = folder.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.contains('.')).ok_or_else(|| Error::invalid("`path` is a folder, for example \"game/forest\""))?;
    let title: String = name.unwrap_or(&title).chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let (things, lights) = pick(s, &names)?;
    std::fs::create_dir_all(&folder).map_err(|e| Error::io(&folder, e))?;
    let before = s.doc.clone();
    let r = write(s, &folder, &title, &things, &lights, more, picture);
    s.doc = before;
    r
}
/// What of it stands in the scene by itself, and which lights do.
fn pick(s: &mut Session, names: &[String]) -> Result<(Vec<String>, Vec<String>)> {
    let d = &s.doc;
    let asset = |n: &str| grew(&d.objects[n]) || d.objects[n].props.contains_key("asset_look");
    // a part comes along with its thing; a finished asset on a finished table is a thing of its own
    let inside = |n: &str| {
        let mut at = d.objects[n].parent.clone();
        while let Some(q) = at { if names.contains(&q) { return true } at = d.objects[&q].parent.clone() }
        false
    };
    // a lid stands for its chest and a body for its skeleton
    let whole = |n: &str| {
        let mut n = n.to_string();
        while !asset(&n) && let Some(q) = bends(&d.objects[&n]).or(d.objects[&n].parent.as_ref()).filter(|q| d.objects.contains_key(*q)) { n = q.clone() }
        n
    };
    let (mut things, mut lights, mut left): (IndexSet<String>, Vec<String>, Vec<String>) = Default::default();
    for n in names {
        let o = &d.objects[n];
        if o.hide_viewport || is_extra(n) || !asset(n) && inside(n) { continue }
        match &o.data {
            ObjectData::Light(l) if d.light(l)?.kind != LightKind::Sun => lights.push(n.clone()),
            _ if d.with_descendants(n).iter().any(|n| solid(d, n) && !is_extra(n) && !d.objects[n].hide_viewport) || matches!(o.data, ObjectData::Armature(_)) => { things.insert(whole(n)); }
            _ => left.push(format!("\"{n}\"")),
        }
    }
    if !left.is_empty() { s.note(format!("left out, because a level has its own or there is nothing to see: {}", left.join(", "))) }
    if things.is_empty() { return Err(Error::invalid("none of these is a visible model")) }
    Ok((things.into_iter().collect(), lights))
}
/// Would both give the same files?
fn same(d: &Doc, a: &str, b: &str) -> bool {
    let wish = |n: &str| { let o = &d.objects[n]; o.props.get(WISH).or(o.props.get(GROUND)).cloned() };
    let (x, y) = (wish(a), wish(b));
    if x.is_some() || y.is_some() { return x == y }
    let pictures = |o: &Object| -> Vec<Vec<u8>> { o.props.get("asset_look").and_then(|l| l["images"].as_array().cloned()).into_iter().flatten().filter_map(|i| Some(d.images.get(i.as_str()?)?.packed.to_vec())).collect() };
    let (p, q) = (d.with_descendants(a), d.with_descendants(b));
    p.len() == q.len() && p.iter().zip(&q).enumerate().all(|(i, (m, n))| {
        let (m, n) = (&d.objects[m], &d.objects[n]);
        let shape = match (&m.data, &n.data) {
            (ObjectData::Mesh(u), ObjectData::Mesh(v)) => u == v || match (d.meshes.get(u), d.meshes.get(v)) {
                (Some(u), Some(v)) => {
                    let form = u.positions[..] == v.positions[..] && u.corner_verts[..] == v.corner_verts[..];
                    form && u.materials == v.materials || form && i > 0 && m.hide_viewport || form && m.props.contains_key("asset_made_of") && m.props.get("asset_made_of") == n.props.get("asset_made_of") && pictures(m) == pictures(n)
                }
                _ => false,
            },
            (ObjectData::Light(u), ObjectData::Light(v)) => u == v || d.lights.get(u) == d.lights.get(v),
            (u, v) => u == v,
        };
        let stands = i == 0 || (m.matrix_parent_inverse * m.matrix_basis()).abs_diff_eq(n.matrix_parent_inverse * n.matrix_basis(), 1e-5);
        shape && stands && m.materials == n.materials && m.modifiers == n.modifiers && m.hide_viewport == n.hide_viewport
    })
}
fn write(s: &mut Session, folder: &Path, title: &str, things: &[String], lights: &[String], more: &Value, picture: bool) -> Result<Value> {
    // everything stands by itself while it is written, also what hung on something else
    let world: Vec<Affine3A> = things.iter().map(|n| s.matrix_world(n)).collect::<Result<_>>()?;
    let shine: Vec<Affine3A> = lights.iter().map(|n| s.matrix_world(n)).collect::<Result<_>>()?;
    let low = things.iter().map(|n| Ok(s.bounds(n)?.min.z)).collect::<Result<Vec<f32>>>()?.into_iter().fold(f32::MAX, f32::min);
    let whole = s.doc.clone();
    for (n, m) in things.iter().zip(&world) {
        let o = s.doc.object_mut(n)?;
        (o.parent, o.parent_bone, o.matrix_parent_inverse) = (None, None, Mat4::IDENTITY);
        o.set_matrix_basis(&Mat4::from(*m));
    }
    // (the first of its kind, its file, how much it was lifted there)
    let mut files: Vec<(String, String, f32)> = vec![];
    let (mut places, mut list, mut all) = (String::new(), vec![], vec![]);
    let turned = |v: Vec3| vec3(v.x, v.z, -v.y);
    for (i, n) in things.iter().enumerate() {
        s.progress(0.9 * i as f32 / things.len() as f32, "Writing")?;
        let m = s.doc.objects[n].matrix_basis();
        let (file, lift) = match files.iter().find(|f| same(&s.doc, &f.0, n)) {
            Some(f) => (f.1.clone(), f.2),
            None => {
                let short: String = n.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
                let file = unique_name(&short, |x| x == title && things.len() + lights.len() > 1 || files.iter().any(|f| f.1 == x)).replace('.', "_");
                let mut lift = 0.0;
                let mut about = json!({ "scene": format!("{file}.tscn") });
                match nature::write(&s.doc.objects[n].clone(), folder, &file)? {
                    Some((names, w)) => { about["triangles"] = w["triangles"].clone(); all.extend(names) }
                    None => {
                        // at the origin and in its own size: the scene around it says where and how large
                        let o = s.doc.object_mut(n)?;
                        (o.location, o.scale) = (Vec3::ZERO, Vec3::ONE);
                        o.set_rotation(Quat::IDENTITY);
                        let mut call = more.clone();
                        for (k, v) in [("object", json!(n)), ("path", json!(folder)), ("name", json!(file)), ("preview", json!(false))] { call[k] = v }
                        let r = s.sub("asset.export", call);
                        s.doc.object_mut(n)?.set_matrix_basis(&m);
                        let r = r?;
                        lift = r["lifted"].as_f64().unwrap_or(0.0) as f32;
                        about["triangles"] = r["triangles"].clone();
                        if !r["lights"].is_null() { about["lights"] = r["lights"].clone() }
                        all.extend(r["files"].as_array().into_iter().flatten().filter_map(|f| Path::new(f.as_str()?).strip_prefix(folder).ok().map(|f| f.display().to_string())).filter(|f| f != "report.json" && f != "README.txt"));
                    }
                }
                about["places"] = json!(0);
                list.push(about);
                files.push((n.clone(), file.clone(), lift));
                (file, lift)
            }
        };
        let kind = files.iter().position(|f| f.1 == file).unwrap_or(0);
        list[kind]["places"] = json!(list[kind]["places"].as_u64().unwrap_or(0) + 1);
        let at = m.transform_point3(Vec3::Z * -lift);
        let (x, y, z, at) = (turned(m.x_axis.truncate()), turned(m.z_axis.truncate()), turned(-m.y_axis.truncate()), turned(at));
        let numbers: Vec<String> = [x.x, y.x, z.x, x.y, y.y, z.y, x.z, y.z, z.z, at.x, at.y, at.z].iter().map(|v| num(*v).to_string()).collect();
        places += &format!("\n[node name=\"{}\" parent=\".\" instance=ExtResource(\"{file}\")]\ntransform = Transform3D({})\n", scene::valid(n), numbers.join(", "));
    }
    for f in ["report.json", "README.txt"] { let _ = std::fs::remove_file(folder.join(f)); }
    for (n, m) in lights.iter().zip(&shine) {
        let ObjectData::Light(l) = &s.doc.objects[n].data else { continue };
        places += &scene::lamp(&**s.doc.light(l)?, m.translation.z - low, m, &scene::valid(n), ".");
    }
    // one thing alone needs no scene around it
    if let ([n], []) = (things, lights) {
        return Ok(json!({ "scene": folder.join(format!("{}.tscn", files[0].1)).display().to_string(), "things": list, "places": 1, "note": format!("\"{n}\" stands at the origin of its own scene") }));
    }
    let head: String = files.iter().map(|(_, f, _)| format!("[ext_resource type=\"PackedScene\" path=\"{f}.tscn\" id=\"{f}\"]\n")).collect();
    let main = format!("{title}.tscn");
    let put = |file: &str, text: String| std::fs::write(folder.join(file), text).map_err(|e| Error::io(folder.join(file), e));
    put(&main, format!("[gd_scene format=3]\n\n{head}\n[node name=\"{title}\" type=\"Node3D\"]\n{places}"))?;
    let kinds: Vec<String> = files.iter().map(|f| format!("{}.tscn", f.1)).collect();
    put("README.txt", format!("1. Copy this folder into your Godot project.\n2. Drag {main} into your level: it places everything ({} things, {} lights of their own) as it stood in Genga.\n3. Or take single things: {}\n4. Collision shapes and the light of a lamp are inside its own .tscn, not in the bare .glb.\n", things.len(), lights.len(), kinds.join(", ")))?;
    all.splice(0..0, [main.clone(), "README.txt".to_string()]);
    if picture {
        s.progress(0.92, "Taking a picture")?;
        s.doc = whole;
        let focus: Vec<String> = things.iter().flat_map(|n| s.doc.with_descendants(n)).filter(|n| solid(&s.doc, n) && !s.doc.objects[n].hide_viewport).collect();
        let d = s.doc.clone();
        let one = shot(s, &d, &Shot { width: 900, height: 600, samples: 32, focus, from: vec3(0.6, -1.0, 0.5) });
        store(&sheet(&[(title.to_string(), one)], 1), Some(&folder.join("preview.png").to_string_lossy()), "asset")?;
        all.push("preview.png".into());
    }
    Ok(json!({
        "scene": folder.join(&main).display().to_string(), "things": list, "places": things.len(), "lights": lights.len(), "files": all,
        "next": format!("copy the folder into the Godot project and drag {main} into the level; it places everything"),
    }))
}
