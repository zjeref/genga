//! glTF meshes as editable meshes: primitives become material slots, and vertices that were split
//! for the graphics card (UV seams, hard edges) are joined again.

use super::*;
use crate::build::*;
use rayon::prelude::*;

/// How the vertices get from the file to Genga.
#[derive(Clone)]
pub enum Bake {
    Rigid(Affine3A),
    /// skinned: per joint, from the file's mesh space to the armature at rest; and the bone names
    /// an empty name: a stand-in for "no bone"
    Skin { joints: Vec<Affine3A>, bones: Vec<String> },
}
pub struct Built {
    pub mesh: Mesh,
    /// (material, has vertex colours) per slot
    pub slots: Vec<(Option<usize>, bool)>,
    pub warnings: Vec<String>,
}

/// Vertices shared by primitives with the same attributes.
#[derive(Default)]
struct Pool {
    first: usize,
    count: usize,
    normals: Option<Vec<[f32; 3]>>,
    uvs: Vec<Option<Vec<[f32; 2]>>>,
    colors: Vec<Option<Vec<[f32; 4]>>>,
    skin: Vec<(Vec<[u32; 4]>, Vec<[f32; 4]>)>,
    morphs: Vec<Option<Vec<[f32; 3]>>>,
    custom: Vec<(String, usize, Vec<[f32; 4]>)>,
}
struct Prim {
    slot: u32,
    /// vertex numbers over all pools
    faces: Polygons,
}

const MAX_SETS: usize = 8;

fn finite(v: Vec3) -> Vec3 {
    if v.is_finite() { v } else { Vec3::ZERO }
}
fn load_pool(f: &File, p: &Value, draco: Vec<(String, Accessor<'static>)>, warnings: &mut Vec<String>) -> Result<(Pool, Vec<Vec3>)> {
    let get = |name: &str| -> Option<Result<Accessor<'_>>> {
        index(&p["attributes"][name]).map(|i| f.accessor(i))
    };
    macro_rules! read {
        ($name:expr, $fill:expr) => {{
            let name: &str = &$name;
            match draco.iter().find(|d| d.0 == name) {
                Some((_, a)) => Some(a.floats(f, $fill)?),
                None => match get(name) {
                    Some(a) => Some(a?.floats(f, $fill)?),
                    None => None,
                },
            }
        }};
    }
    let pos: Vec<[f32; 3]> = read!("POSITION", [0.0; 3]).ok_or_else(|| Error::invalid("a part has no vertex positions"))?;
    let n = pos.len();
    let mut pool = Pool { count: n, ..Default::default() };
    let wrong = |what: &str| format!("{what} of a part do not match its vertices; left out");
    macro_rules! optional {
        ($name:expr, $fill:expr, $what:expr) => {{
            let r: Result<Option<Vec<_>>> = (|| Ok(read!($name, $fill)))();
            match r {
                Ok(Some(v)) if v.len() == n => Some(v),
                Ok(None) => None,
                Ok(Some(_)) => {
                    warnings.push(wrong($what));
                    None
                }
                Err(e) => {
                    warnings.push(format!("{} of a part cannot be read: {e}", $what));
                    None
                }
            }
        }};
    }
    pool.normals = optional!("NORMAL", [0.0; 3], "normals");
    let sets = |prefix: &str| p["attributes"].as_object().into_iter().flatten().filter_map(|(k, _)| k.strip_prefix(prefix)?.parse::<usize>().ok()).filter(|k| *k < MAX_SETS).max().map_or(0, |k| k + 1);
    for k in 0..sets("TEXCOORD_") {
        pool.uvs.push(optional!(format!("TEXCOORD_{k}"), [0.0; 2], "UVs"));
    }
    for k in 0..sets("COLOR_") {
        pool.colors.push(optional!(format!("COLOR_{k}"), [0.0, 0.0, 0.0, 1.0], "colours"));
    }
    for k in 0..sets("JOINTS_") {
        let name = format!("JOINTS_{k}");
        let joints = match draco.iter().find(|d| d.0 == name) {
            Some((_, a)) => a.ints(f),
            None => get(&name).unwrap_or_else(|| Err(Error::invalid("missing"))).and_then(|a| a.ints(f)),
        };
        let weights = optional!(format!("WEIGHTS_{k}"), [0.0; 4], "weights");
        match (joints, weights) {
            (Ok(j), Some(w)) if j.len() == n => pool.skin.push((j, w)),
            _ => warnings.push(wrong("bone numbers")),
        }
    }
    for name in p["attributes"].as_object().into_iter().flatten().map(|e| e.0).filter(|k| k.starts_with('_') && k.len() > 1).take(16) {
        let components = index(&p["attributes"][name]).and_then(|i| f.accessor(i).ok()).map_or(1, |a| a.components);
        if let Some(v) = optional!(name, [0.0; 4], "extra data") {
            pool.custom.push((name[1..].into(), components, v));
        }
    }
    for t in list(&p["targets"]) {
        // targets are never Draco-compressed
        let d = index(&t["POSITION"]).map(|i| f.floats(i, [0.0; 3]));
        pool.morphs.push(match d {
            Some(Ok(v)) if v.len() == n => Some(v),
            None => None,
            _ => {
                warnings.push(wrong("shape keys"));
                None
            }
        });
    }
    Ok((pool, pos.into_iter().map(Vec3::from).collect()))
}

/// Faces and lines of a primitive, as vertex numbers inside its pool.
fn topology(mode: usize, i: &[u32], ngons: bool) -> (Polygons, Vec<[u32; 2]>) {
    let mut lines = vec![];
    let faces = match mode {
        1 => {
            lines.extend(i.chunks_exact(2).map(|c| [c[0], c[1]]));
            vec![]
        }
        2 | 3 => {
            lines.extend(i.windows(2).map(|c| [c[0], c[1]]));
            if let (2, [a, .., b]) = (mode, i) {
                lines.push([*b, *a]);
            }
            vec![]
        }
        4 if ngons => {
            // neighbouring triangles that start at the same vertex are one polygon
            let mut p = Polygons { offsets: vec![0], corners: Vec::with_capacity(i.len()) };
            let mut last = None;
            for t in i.chunks_exact(3) {
                if last == Some(t[0]) && p.corners.last() == Some(&t[1]) {
                    p.corners.push(t[2]);
                    *p.offsets.last_mut().unwrap() += 1;
                } else {
                    p.corners.extend_from_slice(t);
                    p.offsets.push(p.corners.len() as u32);
                }
                last = Some(t[0]);
            }
            return (p, lines);
        }
        4 => i[..i.len() / 3 * 3].to_vec(),
        5 => i.windows(3).enumerate().flat_map(|(k, w)| if k % 2 == 0 { [w[0], w[1], w[2]] } else { [w[1], w[0], w[2]] }).collect(),
        6 => i.get(1..).unwrap_or(&[]).windows(2).flat_map(|w| [i[0], w[0], w[1]]).collect(),
        _ => vec![],
    };
    (Polygons::triangles(faces), lines)
}

pub fn build(f: &File, mesh: &Value, bake: &Bake) -> Result<Built> {
    let mut warnings = vec![];
    let (mut pools, mut keys): (Vec<Pool>, Vec<Option<(&Value, &Value)>>) = Default::default();
    let mut raw: Vec<Vec3> = vec![];
    let (mut prims, mut lines): (Vec<Prim>, Vec<[u32; 2]>) = Default::default();
    let mut points: Vec<std::ops::Range<usize>> = vec![];
    let mut slots: IndexSet<(Option<usize>, bool)> = IndexSet::new();
    let mut names: Vec<&str> = list(&mesh["extras"]["targetNames"]).iter().map(str_of).collect();
    for p in list(&mesh["primitives"]) {
        if names.is_empty() {
            names = list(&p["extras"]["targetNames"]).iter().map(str_of).collect();
        }
        let packed = p["extensions"]["KHR_draco_mesh_compression"].is_object();
        let part: Result<()> = (|| {
            let (mut indices, draco) = if packed { f.draco(p)? } else { (vec![], vec![]) };
            let key = (!packed).then_some((&p["attributes"], &p["targets"]));
            let pool = match key.and_then(|k| keys.iter().position(|o| *o == Some(k))) {
                Some(i) => i,
                None => {
                    let (mut pool, pos) = load_pool(f, p, draco, &mut warnings)?;
                    pool.first = raw.len();
                    if raw.len() + pos.len() > u32::MAX as usize / 2 {
                        return Err(Error::invalid("too many vertices"));
                    }
                    raw.extend(pos);
                    pools.push(pool);
                    keys.push(key);
                    pools.len() - 1
                }
            };
            let (first, count) = (pools[pool].first, pools[pool].count);
            if let (Some(i), false) = (index(&p["indices"]), packed) {
                indices = f.accessor(i)?.ints::<1>(f)?.into_iter().map(|[i]| i).collect();
            } else if !packed {
                f.spend(count * 4)?;
                indices = (0..count as u32).collect();
            }
            if indices.par_iter().any(|i| *i as usize >= count) {
                return Err(Error::invalid("a part refers to vertices that do not exist"));
            }
            indices.par_iter_mut().for_each(|i| *i += first as u32);
            let mode = index(&p["mode"]).unwrap_or(4);
            if mode == 0 {
                points.push(first..first + count);
                return Ok(());
            }
            let (faces, l) = topology(mode, &indices, p["extensions"]["FB_ngon_encoding"].is_object());
            lines.extend(l);
            if faces.len() > 0 {
                let slot = slots.insert_full((index(&p["material"]), pools[pool].colors.first().is_some_and(|c| c.is_some()))).0 as u32;
                prims.push(Prim { slot, faces });
            }
            Ok(())
        })();
        if let Err(e) = part {
            warnings.push(e.to_string());
        }
    }
    if raw.is_empty() {
        return Err(Error::invalid(warnings.first().cloned().unwrap_or_else(|| "it has no surface".into())));
    }
    let bad = raw.par_iter_mut().filter(|p| !p.is_finite()).map(|p| *p = Vec3::ZERO).count();
    if bad > 0 {
        warnings.push(format!("{bad} vertices have impossible positions (not a number); they were moved to the origin"));
    }

    // ---- all polygons in one list
    let mut faces = Polygons { offsets: vec![0], corners: vec![] };
    let mut face_slot = vec![];
    for p in &prims {
        let base = faces.corners.len() as u32;
        faces.corners.extend_from_slice(&p.faces.corners);
        faces.offsets.extend(p.faces.offsets[1..].iter().map(|o| o + base));
        face_slot.resize(faces.len(), p.slot);
    }
    drop(prims);

    // ---- join what belongs together
    let rows = weights(&pools, bake, raw.len());
    let morphs = pools.iter().map(|p| p.morphs.len()).max().unwrap_or(0);
    let tiny = Aabb::from_points(&raw).size().max_element().max(1e-6) * 1e-5;
    let same = |a: u32, b: u32| {
        let (a, b) = (a as usize, b as usize);
        if !rows.is_empty() && !rows_match(&rows[a], &rows[b]) {
            return false;
        }
        morphs == 0 || (0..morphs).all(|k| delta(&pools, k, a).abs_diff_eq(delta(&pools, k, b), tiny))
    };
    let normal = |v: u32| {
        let p = pool_of(&pools, v as usize);
        p.normals.as_ref().map(|n| Vec3::from(n[v as usize - p.first]))
    };
    let joined = join(&raw, &faces, &face_slot, &normal, &same);

    // ---- number the vertices that are used, in the order of the file
    let mut used = vec![false; raw.len()];
    faces.corners.iter().chain(lines.as_flattened()).for_each(|v| used[joined[*v as usize] as usize] = true);
    points.iter().cloned().flatten().for_each(|v| used[joined[v] as usize] = true);
    let mut number = vec![u32::MAX; raw.len()];
    let mut keep: Vec<u32> = vec![];
    for (v, u) in used.iter().enumerate() {
        if *u {
            number[v] = keep.len() as u32;
            keep.push(v as u32);
        }
    }
    let vert = |v: u32| number[joined[v as usize] as usize];

    // ---- transform; blended skins may need another place per vertex
    let place: Vec<Affine3A> = match bake {
        Bake::Rigid(m) => vec![*m],
        Bake::Skin { joints, .. } => {
            let first = joints.first().copied().unwrap_or(Affine3A::IDENTITY);
            let size = 1e-4 * raw.iter().fold(1e-3f32, |a, p| a.max(first.transform_vector3(*p).abs().max_element()));
            if joints.iter().all(|m| m.translation.abs_diff_eq(first.translation, size) && m.matrix3.abs_diff_eq(first.matrix3, 1e-4 * first.matrix3.x_axis.length().max(1e-6))) || rows.is_empty() {
                vec![first]
            } else {
                rows.par_iter().map(|r| blend(joints, r)).collect()
            }
        }
    };
    let at = |v: u32| if place.len() == 1 { &place[0] } else { &place[v as usize] };
    let positions: Vec<Vec3> = keep.par_iter().map(|v| finite(at(*v).transform_point3(raw[*v as usize]))).collect();
    let mirrored = place[0].matrix3.determinant() < 0.0;

    // ---- faces without the ones that collapsed
    let mut corner_raw: Vec<u32> = Vec::with_capacity(faces.corners.len());
    let mut clean = Polygons { offsets: vec![0], corners: Vec::with_capacity(faces.corners.len()) };
    let mut slot_of = Vec::with_capacity(face_slot.len());
    let mut polygon: Vec<u32> = vec![];
    for k in 0..faces.len() {
        polygon.clear();
        for r in &faces.corners[faces.offsets[k] as usize..faces.offsets[k + 1] as usize] {
            if polygon.last().is_none_or(|l| vert(*l) != vert(*r)) {
                polygon.push(*r);
            }
        }
        while polygon.len() > 1 && vert(polygon[0]) == vert(*polygon.last().unwrap()) {
            polygon.pop();
        }
        if polygon.len() < 3 {
            continue;
        }
        if mirrored {
            polygon.reverse();
        }
        corner_raw.extend_from_slice(&polygon);
        clean.corners.extend(polygon.iter().map(|r| vert(*r)));
        clean.offsets.push(clean.corners.len() as u32);
        slot_of.push(face_slot[k]);
    }
    let mut loose: Vec<[u32; 2]> = lines.iter().map(|l| l.map(vert)).filter(|l| l[0] != l[1]).collect();
    loose.sort_unstable();
    let mut m = build::mesh(positions, clean, &loose);
    if slots.len() > 1 {
        m.face_material = slot_of.into();
    }

    // ---- data per corner
    let lookup = |v: u32| {
        let p = pool_of(&pools, v as usize);
        (p, v as usize - p.first)
    };
    for k in 0..pools.iter().map(|p| p.uvs.len()).max().unwrap_or(0) {
        let data: Vec<Vec2> = corner_raw.par_iter().with_min_len(4096).map(|v| {
            let (p, i) = lookup(*v);
            let uv = p.uvs.get(k).and_then(|u| u.as_ref()).map_or([0.0; 2], |u| u[i]);
            if uv[0].is_finite() && uv[1].is_finite() { vec2(uv[0], 1.0 - uv[1]) } else { Vec2::ZERO }
        }).collect();
        m.uv_maps.push(UvMap { name: uv_name(k), data: data.into() });
    }
    for k in 0..pools.iter().map(|p| p.colors.len()).max().unwrap_or(0) {
        let color = |v: u32| {
            let (p, i) = lookup(v);
            p.colors.get(k).and_then(|u| u.as_ref()).map_or([1.0; 4], |u| u[i]).map(|c| if c.is_finite() { c } else { 0.0 })
        };
        let smooth = corner_raw.par_iter().all(|v| color(*v) == color(joined[*v as usize]));
        let (domain, data) = if smooth { (Domain::Point, keep.par_iter().map(|v| color(*v)).collect::<Vec<_>>()) } else { (Domain::Corner, corner_raw.par_iter().map(|v| color(*v)).collect()) };
        m.colors.push(ColorAttribute { name: numbered(COLOR_NAME, k), domain, data: data.into() });
    }
    if pools.iter().any(|p| p.normals.is_some()) {
        let flat = m.face_normals();
        let offsets = m.face_offsets.clone();
        let turn: Vec<Mat3A> = place.iter().map(|m| m.matrix3.inverse().transpose()).collect();
        let normals: Vec<Vec3> = (0..m.face_count()).into_par_iter().flat_map_iter(|f| {
            let (flat, corner_raw, turn, normal) = (flat[f], &corner_raw, &turn, &normal);
            (offsets[f] as usize..offsets[f + 1] as usize).map(move |c| {
                let v = corner_raw[c];
                let n = normal(v).map_or(Vec3::ZERO, |n| (turn[if turn.len() == 1 { 0 } else { v as usize }] * n).normalize_or_zero());
                if n.is_finite() && n != Vec3::ZERO { n } else { flat }
            })
        }).collect();
        build::set_normals(&mut m, normals);
    }

    // ---- data per vertex
    if let (Bake::Skin { bones, .. }, false) = (bake, rows.is_empty()) {
        let mut have = vec![false; bones.len()];
        keep.iter().flat_map(|v| &rows[*v as usize]).for_each(|w| have[w.group as usize] = true);
        let mut group = vec![0; bones.len()];
        for (b, _) in have.iter().enumerate().filter(|h| *h.1) {
            group[b] = m.vertex_groups.len() as u32;
            m.vertex_groups.push(bones[b].clone());
        }
        let rows: Vec<Vec<VertWeight>> = keep.par_iter().map(|v| rows[*v as usize].iter().map(|w| VertWeight { group: group[w.group as usize], weight: w.weight }).collect()).collect();
        m.deform = Deform::from_rows(&rows);
    }
    if morphs > 0 {
        m.shape_keys.push(ShapeKey { name: "Basis".into(), positions: m.positions.clone() });
        for k in 0..morphs {
            let wanted = names.get(k).copied().filter(|n| !n.is_empty()).map_or_else(|| format!("Key {}", k + 1), clean_name);
            let name = unique_name(&wanted, |n| m.shape_keys.iter().any(|s| s.name == n));
            let moved: Vec<Vec3> = keep.par_iter().zip(&m.positions[..]).map(|(v, p)| {
                let d = delta(&pools, k, *v as usize);
                if d.is_finite() { finite(*p + at(*v).transform_vector3(d)) } else { *p }
            }).collect();
            // a key that moves nothing shares its data with the basis
            let positions = if moved[..] == m.positions[..] { m.positions.clone() } else { moved.into() };
            m.shape_keys.push(ShapeKey { name, positions });
        }
    }
    let mut custom: IndexMap<&str, usize> = IndexMap::new();
    pools.iter().flat_map(|p| &p.custom).for_each(|c| { custom.insert(&c.0, c.1); });
    for (name, components) in custom {
        let value = |v: &u32| {
            let (p, i) = lookup(*v);
            p.custom.iter().find(|c| c.0 == name).map_or([0.0; 4], |c| c.2[i])
        };
        let data = match components {
            1 => AttributeData::Float(keep.iter().map(|v| value(v)[0]).collect()),
            2 | 3 => AttributeData::Vector(keep.iter().map(|v| Vec3::from_slice(&value(v))).collect()),
            _ => AttributeData::Color(keep.iter().map(value).collect()),
        };
        m.attributes.push(Attribute { name: name.into(), domain: Domain::Point, data });
    }
    Ok(Built { mesh: m, slots: slots.into_iter().collect(), warnings })
}

fn pool_of(pools: &[Pool], v: usize) -> &Pool {
    if pools.len() == 1 { &pools[0] } else { &pools[pools.partition_point(|p| p.first <= v) - 1] }
}
fn delta(pools: &[Pool], k: usize, v: usize) -> Vec3 {
    let p = pool_of(pools, v);
    p.morphs.get(k).and_then(|m| m.as_ref()).map_or(Vec3::ZERO, |m| m[v - p.first].into())
}
/// Per vertex: joint numbers and weights without zeros and repeats, strongest first.
fn weights(pools: &[Pool], bake: &Bake, total: usize) -> Vec<Vec<VertWeight>> {
    let Bake::Skin { bones, .. } = bake else { return vec![] };
    if pools.iter().all(|p| p.skin.is_empty()) {
        return vec![];
    }
    (0..total).into_par_iter().with_min_len(4096).map(|v| {
        let p = pool_of(pools, v);
        let mut row: Vec<VertWeight> = vec![];
        for (j, w) in &p.skin {
            for k in 0..4 {
                let (group, weight) = (j[v - p.first][k], w[v - p.first][k]);
                if weight > 0.0 && weight.is_finite() && bones.get(group as usize).is_some_and(|b| !b.is_empty()) {
                    match row.iter_mut().find(|r| r.group == group) {
                        Some(r) => r.weight += weight,
                        None => row.push(VertWeight { group, weight }),
                    }
                }
            }
        }
        row.sort_by(|a, b| b.weight.total_cmp(&a.weight).then(a.group.cmp(&b.group)));
        row
    }).collect()
}
fn rows_match(a: &[VertWeight], b: &[VertWeight]) -> bool {
    const TINY: f32 = 0.01;
    let one = |a: &[VertWeight], b: &[VertWeight]| a.iter().all(|x| (b.iter().find(|y| y.group == x.group).map_or(0.0, |y| y.weight) - x.weight).abs() < TINY);
    a == b || (one(a, b) && one(b, a))
}
fn blend(joints: &[Affine3A], row: &[VertWeight]) -> Affine3A {
    let total: f32 = row.iter().map(|w| w.weight).sum();
    if total <= 0.0 {
        return joints.first().copied().unwrap_or(Affine3A::IDENTITY);
    }
    let mut m = Affine3A::ZERO;
    for w in row {
        let (j, k) = (&joints[w.group as usize], w.weight / total);
        m.matrix3 += j.matrix3 * k;
        m.translation += j.translation * k;
    }
    m
}

/// For each vertex the vertex that stands for it. Two vertices are joined when they are at the same
/// place and an edge connects the surface across them. Surfaces that only touch (the two sides of a
/// double-sided leaf, a decal on a wall) stay apart.
fn join(pos: &[Vec3], faces: &Polygons, slot: &[u32], normal: &(dyn Fn(u32) -> Option<Vec3> + Sync), same: &(dyn Fn(u32, u32) -> bool + Sync)) -> Vec<u32> {
    let mut parent: Vec<u32> = (0..pos.len() as u32).collect();
    let (place, unique) = weld(pos);
    if unique.len() == pos.len() {
        return parent;
    }
    fn root(parent: &mut [u32], mut v: u32) -> u32 {
        while parent[v as usize] != v {
            parent[v as usize] = parent[parent[v as usize] as usize];
            v = parent[v as usize];
        }
        v
    }
    /// one side of an edge: face, vertex at the lower place, vertex at the higher place
    #[derive(Clone, Copy)]
    struct Half {
        key: u64,
        face: u32,
        low: u32,
        high: u32,
        forward: bool,
    }
    let mut halves: Vec<Half> = (0..faces.len()).into_par_iter().with_min_len(1024).flat_map_iter(|f| {
        let c = &faces.corners[faces.offsets[f] as usize..faces.offsets[f + 1] as usize];
        let place = &place;
        (0..c.len()).filter_map(move |i| {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            let (pa, pb) = (place[a as usize], place[b as usize]);
            if pa == pb {
                return None;
            }
            let forward = pa < pb;
            let (low, high) = if forward { (a, b) } else { (b, a) };
            Some(Half { key: (pa.min(pb) as u64) << 32 | pa.max(pb) as u64, face: f as u32, low, high, forward })
        })
    }).collect();
    halves.par_sort_unstable_by_key(|h| (h.key, h.face, h.forward));
    let normals = |h: &Half| match (normal(h.low), normal(h.high)) {
        (Some(a), Some(b)) => [a, b],
        _ => {
            let c = &faces.corners[faces.offsets[h.face as usize] as usize..];
            let p = |i: usize| pos[c[i] as usize];
            [(p(1) - p(0)).cross(p(2) - p(0)).normalize_or_zero(); 2]
        }
    };
    let likeness = |a: &Half, b: &Half| {
        let (a, b) = (normals(a), normals(b));
        [a[0].dot(b[0]), a[1].dot(b[1])]
    };
    // the front and the back of one sheet
    let back_to_back = |a: &Half, b: &Half| likeness(a, b).iter().all(|d| *d < -0.9999);
    let mut unite = |a: &Half, b: &Half| {
        for (x, y) in [(a.low, b.low), (a.high, b.high)] {
            if x != y {
                let (x, y) = (root(&mut parent, x), root(&mut parent, y));
                if x != y && same(x, y) {
                    parent[x.max(y) as usize] = x.min(y);
                }
            }
        }
    };
    let mut pairs: Vec<(u32, usize, usize)> = vec![];
    let mut at = 0;
    while at < halves.len() {
        let end = at + halves[at..].iter().take_while(|h| h.key == halves[at].key).count();
        let group = &halves[at..end];
        at = end;
        match group {
            [_] => {}
            [a, b] => {
                if a.forward != b.forward && ((a.low == b.low && a.high == b.high) || !back_to_back(a, b)) {
                    unite(a, b);
                }
            }
            // absurd fans of faces around one edge are not surfaces
            _ if group.len() > 64 => {}
            _ => {
                // several surfaces meet here: match the halves that fit best
                pairs.clear();
                for (i, a) in group.iter().enumerate().filter(|a| a.1.forward) {
                    for (k, b) in group.iter().enumerate().filter(|b| !b.1.forward) {
                        let split = 2 - (a.low == b.low) as u32 - (a.high == b.high) as u32;
                        let apart = 2.0 - likeness(a, b).iter().sum::<f32>();
                        let other = (slot[a.face as usize] != slot[b.face as usize]) as u32;
                        // smaller = better
                        pairs.push((split * 1_000_000 + (apart.clamp(0.0, 4.0) * 100.0) as u32 * 1000 + other * 500 + a.face.abs_diff(b.face).min(499), i, k));
                    }
                }
                pairs.sort_unstable();
                let mut taken = 0u64;
                for &(_, i, k) in &pairs {
                    if taken >> i & 1 == 0 && taken >> k & 1 == 0 {
                        taken |= 1 << i | 1 << k;
                        if !back_to_back(&group[i], &group[k]) {
                            unite(&group[i], &group[k]);
                        }
                    }
                }
            }
        }
    }
    (0..pos.len() as u32).map(|v| root(&mut parent, v)).collect()
}
