//! Fine shape: patterns for brushes and whole surfaces, sculpting levels, face groups.

use super::edit::yes;
use super::*;
use crate::domains::{num, xyz};
use genga_geo::{edit::refine, sculpt::{self, Emboss, Lay, PATTERNS, Pattern, Pressed, Split}};

const RAD: f32 = std::f32::consts::PI / 180.0;

/// A built-in pattern by name, or a picture: a file, or an image of the document. Returns also how
/// large one repeat is compared with the brush.
pub fn pattern(doc: &Doc, name: &str) -> Result<(Pattern, Lay, f32)> {
    let unknown = match Pattern::named(name) {
        Ok(p) => return Ok(p),
        Err(e) => e,
    };
    let path = doc.resolve_path(name);
    let read = |b: &[u8]| image::load_from_memory(b).map_err(|e| Error::other(format!("\"{name}\" is no picture that can be read: {e}")));
    let img = if path.is_file() {
        read(&std::fs::read(&path).map_err(|e| Error::other(format!("{}: {e}", path.display())))?)?
    } else if let Ok(i) = doc.image(name) {
        if i.packed.is_empty() {
            let at = doc.resolve_path(&i.filepath);
            read(&std::fs::read(&at).map_err(|e| Error::other(format!("{}: {e}", at.display())))?)?
        } else {
            read(&i.packed)?
        }
    } else if name.contains('.') || name.contains('/') {
        return Err(Error::invalid(format!("there is no picture at {}; built-in patterns are {}", path.display(), PATTERNS.map(|p| p.0).join(", "))));
    } else {
        return Err(unknown);
    };
    let g = img.to_luma_alpha32f();
    // what is see-through leaves the surface alone
    let light: Vec<f32> = g.pixels().map(|p| p.0[0] * p.0[1]).collect();
    Ok((Pattern::picture(g.width() as usize, g.height() as usize, &light, false)?, Lay::Stamp, 1.0))
}

/// Press a pattern into the whole surface of an object, or a part of it: the skin of cast iron,
/// hammered sheet, leather, bark, stone. Real relief, not only a picture of it.
/// Patterns: cast, hammered, dents, scratches, brushed, knurl, tread, cracks, pores, wrinkles, leather,
/// scales, weave, bark, stone, or a picture file (white = high). Edges stay straight (`edges`). The mesh
/// needs faces much smaller than the pattern: pass `detail`, or add levels first (mesh.levels), which
/// also keep the rough shape for later changes. For a game, bake the result with mesh.bake.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EmbossP {
    /// default: the selection
    objects: Option<Names>,
    pattern: String,
    /// metres until the pattern repeats; default: a third of the object
    size: Option<f32>,
    /// metres from low to high; less than 0 turns it inside out. Default: a hundredth of `size`
    depth: Option<f32>,
    /// default: everything, except what is masked
    select: Option<Select>,
    /// give the surface triangles with sides of about this length first, metres (try size / 60)
    detail: Option<f32>,
    /// metres beside sharp edges and open borders where the pattern fades out; default: size / 20
    edges: Option<f32>,
    /// edges bent by more than this many degrees are sharp
    #[serde(default = "thirty")]
    angle: f32,
    /// turn the pattern, degrees
    #[serde(default)]
    roll: f32,
    /// write into this shape key, made when missing: a layer that can be turned up and down later
    /// with mesh.shape_key {"name": .., "value": 0.5}
    layer: Option<String>,
}
fn thirty() -> f32 {
    30.0
}
fn emboss_op(s: &mut Session, p: EmbossP) -> Result<Value> {
    finite("size", [p.size.unwrap_or(1.0), p.depth.unwrap_or(0.0), p.detail.unwrap_or(1.0), p.edges.unwrap_or(0.0), p.angle, p.roll])?;
    if p.size.is_some_and(|x| x <= 0.0) || p.detail.is_some_and(|x| x <= 0.0) {
        return Err(Error::invalid("\"size\" and \"detail\" must be more than 0"));
    }
    let (pat, _, _) = pattern(&s.doc, &p.pattern)?;
    let pat = Arc::new(pat);
    let (lo, hi) = pat.range();
    let names = s.targets(p.objects.as_ref())?;
    let mut out = vec![];
    for (i, name) in names.iter().enumerate() {
        s.progress(i as f32 / names.len() as f32, name)?;
        if names.len() > 1 && !matches!(s.doc.object(name)?.data, ObjectData::Mesh(_)) {
            continue;
        }
        let mut w = Work::sized(s, Some(name))?;
        if w.mesh.face_count() == 0 {
            return Err(Error::invalid(format!("\"{name}\" has no faces")));
        }
        let size = p.size.unwrap_or_else(|| (w.mesh.bounds().size().max_element() / 3.0).max(1e-4));
        let depth = p.depth.unwrap_or(size * 0.01);
        if let Some(d) = p.detail {
            let on = w.flags(&p.select, Domain::Face, Missing::Any)?;
            let area: f32 = (0..w.mesh.face_count()).filter(|f| on[*f]).map(|f| w.mesh.face_normal_raw(f).length() * 0.5).sum();
            let faces = area / (0.43 * d * d);
            if faces > 6e6 {
                return Err(Error::invalid(format!("a detail of {} on \"{name}\" means about {:.0} million triangles; use a bigger one", num(d), faces / 1e6)));
            }
            // the marks travel with the faces while they are divided
            const ON: &str = ".genga_emboss";
            w.mesh.attributes.push(Attribute { name: ON.into(), domain: Domain::Face, data: AttributeData::Int(on.iter().map(|x| *x as i32).collect::<Vec<_>>().into()) });
            let marked = |m: &Mesh, f: u32| m.attributes.iter().any(|a| a.name == ON && matches!(&a.data, AttributeData::Int(d) if d[f as usize] != 0));
            let mut m = refine(&w.mesh, None, d, |m, _, f| marked(m, f))?;
            let on: Vec<bool> = (0..m.face_count() as u32).map(|f| marked(&m, f)).collect();
            m.attributes.retain(|a| a.name != ON);
            m.face_select = on.iter().map(|x| *x as u8).collect::<Vec<_>>().into();
            let mut verts = vec![0u8; m.vert_count()];
            (0..m.face_count()).filter(|f| on[*f]).for_each(|f| m.face_verts(f).iter().for_each(|v| verts[*v as usize] = 1));
            m.vert_select = verts.into();
            m.levels = None;
            w.mesh = m;
        }
        let n = w.mesh.vert_count();
        let mut weight = vec![1.0f32; n];
        if p.detail.is_some() {
            weight.iter_mut().zip(w.mesh.vert_select.iter()).for_each(|(w, s)| *w = *s as f32);
        } else if p.select.is_some() || w.editing {
            weight.iter_mut().zip(w.flags(&p.select, Domain::Point, Missing::Any)?).for_each(|(w, on)| *w = on as u8 as f32);
        }
        if let Some(AttributeData::Float(mask)) = w.mesh.attributes.iter().find(|a| a.name == sculpt::MASK).map(|a| &a.data) {
            weight.iter_mut().zip(mask.iter()).for_each(|(w, m)| *w *= 1.0 - m);
        }
        // how long edges are where the pattern goes
        let long = { let l: Vec<f32> = w.mesh.edges.iter().filter(|e| weight[e[0] as usize] > 0.0).map(|e| w.mesh.positions[e[0] as usize].distance(w.mesh.positions[e[1] as usize])).collect(); l.iter().sum::<f32>() / l.len().max(1) as f32 };
        if long > size / 16.0 {
            s.note(format!("the faces of \"{name}\" are {} m wide, too coarse for a pattern of {} m; pass \"detail\": {}", num(long), num(size), num(size / 60.0)));
        }
        let o = Emboss { depth: depth / (hi - lo).max(1e-6), edges: p.edges.unwrap_or(size / 20.0).max(0.0), sharp: p.angle * RAD };
        let pressed = Pressed { pattern: pat.clone(), lay: Lay::Surface, size, roll: p.roll * RAD };
        let key = match &p.layer {
            Some(l) => Some(layer(&mut w.mesh, l)),
            None => None,
        };
        let was = genga_geo::edit::shape(&w.mesh, key);
        let new = sculpt::emboss(&w.mesh, key, &weight, &pressed, &o);
        let most = was.iter().zip(&new).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max);
        genga_geo::edit::set_shape(&mut w.mesh, key, new);
        let mesh = std::mem::take(&mut w.mesh);
        let mut r = w.store(s, mesh)?;
        if let Some(l) = &p.layer {
            s.doc.object_mut(name)?.shape_keys.entry(l.clone()).or_insert(1.0);
        }
        r["furthest"] = json!(most);
        out.push(tidy(r));
    }
    Ok(if out.len() == 1 { out.pop().unwrap() } else { json!({ "objects": out }) })
}
/// The shape key with this name, made from the basis when it is missing.
fn layer(m: &mut Mesh, name: &str) -> usize {
    if m.shape_keys.is_empty() {
        m.shape_keys.push(ShapeKey { name: "Basis".into(), positions: m.positions.clone() });
    }
    m.shape_keys.iter().position(|k| k.name == name).unwrap_or_else(|| {
        m.shape_keys.push(ShapeKey { name: name.into(), positions: m.positions.clone() });
        m.shape_keys.len() - 1
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum LevelAction {
    /// say what there is
    #[default]
    Info,
    /// put `count` finer levels on top and go to the finest
    Add,
    /// work on `level`
    Go,
    /// keep the mesh as it is now and forget the other levels
    Flatten,
}
/// Sculpt from rough to fine: every level has four times as many faces as the one below. Change the big
/// shape on a rough level, and the details of the finer ones go along; go back up and they are all there.
/// Level 0 is the roughest. Layers on top of that are shape keys: sculpt with `shape_key`, and turn
/// them up and down with mesh.shape_key.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LevelsP {
    object: Option<String>,
    #[serde(default)]
    action: LevelAction,
    /// add: how many
    count: Option<u32>,
    /// go: which one; -1 is the finest
    level: Option<i32>,
    /// add: round the shape like a subdivision surface; false keeps flat sides and edges as they are
    #[serde(default = "yes")]
    smooth: bool,
}
fn levels_op(s: &mut Session, p: LevelsP) -> Result<Value> {
    let w = Work::plain(s, p.object.as_deref())?;
    let (now, all) = sculpt::level_of(&w.mesh);
    let out = match p.action {
        LevelAction::Info => None,
        LevelAction::Add => Some(sculpt::add_levels(&w.mesh, p.count.unwrap_or(1).clamp(1, 20) as usize, p.smooth)?),
        LevelAction::Go => {
            let l = p.level.ok_or_else(|| Error::invalid("\"go\" needs \"level\": 0 is the roughest, -1 the finest"))?;
            let l = if l < 0 { all as i32 + l } else { l };
            Some(sculpt::go_to_level(&w.mesh, l.max(0) as usize)?)
        }
        LevelAction::Flatten => Some(Mesh { levels: None, ..w.mesh.clone() }),
    };
    let object = w.object.clone();
    let mut r = match out {
        Some(m) => w.store(s, m)?,
        None => counts(&object, &w.mesh),
    };
    let m = s.doc.mesh_of(&object)?;
    let (at, n) = sculpt::level_of(m);
    r["level"] = json!(at);
    r["levels"] = json!(n);
    if let Some(l) = &m.levels {
        r["faces_per_level"] = l.below.iter().map(|x| x.mesh.face_count()).chain([m.face_count()]).chain(l.above.iter().map(|x| x.mesh.face_count())).collect();
    }
    if p.action == LevelAction::Info && (now, all) == (0, 1) {
        s.note("no levels yet; mesh.levels {\"action\": \"add\", \"count\": 3} makes some");
    }
    Ok(r)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum GroupBy {
    /// one group for what `select` picks
    #[default]
    Select,
    /// one for each piece that is not connected to others
    Pieces,
    /// divide at edges sharper than `angle`
    Sharp,
    /// one for each material
    Materials,
    /// divide at UV seams
    Seams,
    /// one for what is masked
    Mask,
    /// leave them as they are, to give names or to see the picture again
    Keep,
    /// forget all groups
    Clear,
}
/// Face groups: parts of the surface with a number. Brushes stay inside one with {"within": true}, and
/// every `select` takes {"face_group": 2}, [2, 5] or a name. Make them from the shape (`by`) or from a selection.
///
/// The way to pick parts of a mesh that is all one piece: `{"by": "sharp"}` or `{"by": "pieces"}`, look at `picture` with the numbers on the parts, then give names: `{"by": "keep", "names": {"wheels": [3, 4], "door": 7}}`. From then on every operator takes `"select": {"face_group": "wheels"}`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GroupsP {
    object: Option<String>,
    #[serde(default)]
    by: GroupBy,
    /// by "select": the faces of the new group
    select: Option<Select>,
    /// by "sharp": degrees
    #[serde(default = "thirty")]
    angle: f32,
    /// names for groups: {"wheels": [3, 4], "door": 7}. An empty list forgets a name
    names: Option<std::collections::BTreeMap<String, Numbers>>,
    /// false: no picture with the numbers
    #[serde(default = "yes")]
    picture: bool,
}
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum Numbers {
    One(i32),
    Some(Vec<i32>),
}
fn groups_op(s: &mut Session, p: GroupsP) -> Result<Value> {
    finite("angle", [p.angle])?;
    let w = Work::plain(s, p.object.as_deref())?;
    let n = w.mesh.face_count();
    let mut old = sculpt::face_groups(&w.mesh);
    if old.is_empty() {
        old = vec![1; n];
    }
    let next = old.iter().max().map_or(1, |x| x + 1);
    let put = |on: &dyn Fn(usize) -> bool| -> Vec<i32> { old.iter().enumerate().map(|(f, g)| if on(f) { next } else { *g }).collect() };
    let new = match p.by {
        GroupBy::Select => { let on = w.flags(&p.select, Domain::Face, NONE)?; put(&|f| on[f]) }
        GroupBy::Mask => {
            let mask = w.mesh.attributes.iter().find(|a| a.name == sculpt::MASK).and_then(|a| match &a.data { AttributeData::Float(d) => Some(d.clone()), _ => None }).ok_or_else(|| Error::invalid("nothing is masked; paint a mask with mesh.sculpt {\"brush\": \"mask\"} or set one with mesh.mask"))?;
            put(&|f| { let v = w.mesh.face_verts(f); v.iter().map(|v| mask[*v as usize]).sum::<f32>() > 0.5 * v.len() as f32 })
        }
        GroupBy::Pieces => sculpt::split_groups(&w.mesh, Split::Pieces),
        GroupBy::Sharp => sculpt::split_groups(&w.mesh, Split::Sharp(p.angle * RAD)),
        GroupBy::Materials => sculpt::split_groups(&w.mesh, Split::Material),
        GroupBy::Seams => sculpt::split_groups(&w.mesh, Split::Seams),
        GroupBy::Keep => old.clone(),
        GroupBy::Clear => vec![],
    };
    let mut count: std::collections::BTreeMap<i32, usize> = Default::default();
    new.iter().for_each(|g| *count.entry(*g).or_default() += 1);
    let mut m = w.mesh.clone();
    sculpt::write_groups(&mut m, &new);
    for (name, g) in p.names.iter().flatten() {
        let g = match g { Numbers::One(g) => vec![*g], Numbers::Some(g) => g.clone() };
        if let Some(g) = g.iter().find(|g| !count.contains_key(g)) {
            return Err(Error::invalid(format!("there is no face group {g} for \"{name}\"; there are 1 to {}", count.keys().max().unwrap_or(&1))));
        }
        sculpt::name_faces(&mut m, name, |f| g.contains(new.get(f).unwrap_or(&1)));
    }
    // where the large ones are, for someone who cannot see the picture
    let normals = m.face_normals();
    let mut large: IndexMap<i32, (f32, Aabb, Vec3)> = IndexMap::new();
    for (f, g) in new.iter().enumerate() {
        let x = large.entry(*g).or_insert((0.0, Aabb::EMPTY, Vec3::ZERO));
        let v = m.face_verts(f);
        let p = |i: usize| m.positions[v[i % v.len()] as usize] - m.positions[v[0] as usize];
        let a = (1..v.len()).map(|i| p(i).cross(p(i + 1))).sum::<Vec3>().length() / 2.0;
        x.0 += a;
        x.1 = x.1.union(&Aabb::from_points(m.face_verts(f).iter().map(|v| &m.positions[*v as usize])));
        x.2 += normals[f] * a;
    }
    large.sort_by(|_, a, _, b| b.0.total_cmp(&a.0));
    let named: Vec<String> = sculpt::face_names(&m);
    let shown = (p.picture && count.len() > 1).then(|| pictures::numbered(&m, &new));
    let mut r = w.store(s, m)?;
    r["groups"] = json!(count.len());
    r["faces_per_group"] = count.iter().take(40).map(|(g, n)| (g.to_string(), json!(n))).collect();
    if count.len() > 1 {
        r["largest"] = large.iter().take(30).map(|(g, (a, b, n))| json!({ "group": g, "center": xyz(b.center()), "size": xyz(b.size()), "area": num(*a), "facing": if n.length() > a * 0.7 { xyz(n.normalize_or_zero()) } else { json!("all around") } })).collect();
    }
    if !named.is_empty() { r["names"] = json!(named) }
    if let Some(i) = shown { r["picture"] = json!(pictures::store(&i, None, "groups")?) }
    if matches!(p.by, GroupBy::Select | GroupBy::Mask) {
        r["group"] = json!(next);
    }
    Ok(r)
}

pub(super) fn register(r: &mut Registry) {
    r.op("mesh.emboss", emboss_op);
    r.op("mesh.levels", levels_op);
    r.op("mesh.face_groups", groups_op);
}
