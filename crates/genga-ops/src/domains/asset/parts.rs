//! Which faces are helmet, armour or lid: painted by name in the pictures, brought onto the mesh.

use super::{held::calm, *};
use genga_core::glam::Vec2;
use genga_gen::likeness::{self, Eye};
use genga_io::paint::Level;

/// A stiff part: what the painter is asked for, in which colour, and whether there is one on each side.
pub struct Part {
    name: &'static str,
    words: &'static str,
    color: [bool; 3],
    pair: bool,
}
const fn part(name: &'static str, words: &'static str, color: [bool; 3], pair: bool) -> Part {
    Part { name, words, color, pair }
}
const ARMOUR: &[Part] = &[
    part("helmet", "a helmet or hat pure red", [true, false, false], false),
    part("shoulder", "shoulder plates pure blue", [false, false, true], true),
    part("forearm", "forearm guards pure magenta", [true, false, true], true),
    part("shin", "shin guards pure cyan", [false, true, true], true),
    part("chest", "breast and back plate pure yellow", [true, true, false], false),
];
const LID: &[Part] = &[part("lid", "the lid or door that opens", [true, false, true], false)];
/// The stiff parts that this kind may have. (asset.rig finds the wheels of a vehicle by their shape, on both sides.)
pub fn of(kind: Kind) -> &'static [Part] {
    match kind {
        Kind::Human => ARMOUR,
        Kind::Openable => LID,
        _ => &[],
    }
}
/// Asks for all of them in one picture.
pub fn mark(kind: Kind) -> String {
    let parts = of(kind);
    if kind != Kind::Human {
        return format!("Paint {} in one flat pure magenta colour without shading. Leave everything else exactly as it is.", parts[0].words);
    }
    format!("Colour the pieces that it wears flat, without shading: {}. Pieces that it does not wear are left out. Leave skin, hands, feet, belt, cloth and everything else exactly as it is.", parts.iter().map(|p| p.words).collect::<Vec<_>>().join(", "))
}
/// Where a picture was painted in this colour. The painter shades it and is not exact with the hue, but a
/// place that looks as before was not painted.
pub fn painted(before: &RgbaImage, after: &RgbaImage, color: [bool; 3]) -> Vec<bool> {
    let after = if after.dimensions() == before.dimensions() { after.clone() } else { image::imageops::resize(after, before.width(), before.height(), image::imageops::FilterType::Triangle) };
    // degrees around the colour circle, and how strong
    let hue = |p: [f32; 3]| {
        let (hi, lo) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
        let d = (hi - lo).max(1e-6);
        let h = if hi == p[0] { (p[1] - p[2]) / d } else if hi == p[1] { 2.0 + (p[2] - p[0]) / d } else { 4.0 + (p[0] - p[1]) / d };
        (h * 60.0, (hi - lo) / hi.max(1e-6), hi)
    };
    let want = hue(color.map(|c| if c { 255.0 } else { 0.0 })).0;
    before
        .pixels()
        .zip(after.pixels())
        .map(|(a, b)| {
            let (h, strong, bright) = hue([b[0] as f32, b[1] as f32, b[2] as f32]);
            let off = ((h - want + 540.0).rem_euclid(360.0) - 180.0).abs();
            a[3] > 60 && strong > 0.5 && bright > 60.0 && off < 31.0 && (0..3).any(|c| a[c].abs_diff(b[c]) > 45)
        })
        .collect()
}

/// A picture with the parts painted in it, and the camera that shows the mesh like it.
pub struct Seen {
    pub before: RgbaImage,
    pub after: RgbaImage,
    pub eye: Eye,
}
/// The mean of a texture on each face.
fn on_faces(m: &Mesh, texture: &RgbaImage) -> Vec<Vec3> {
    let Some(uv) = m.uv_maps.first() else { return vec![Vec3::ZERO; m.face_count()] };
    let (w, h) = (texture.width() as f32, texture.height() as f32);
    let at = |p: Vec2| { let p = texture.get_pixel((p.x * w).clamp(0.0, w - 1.0) as u32, ((1.0 - p.y) * h).clamp(0.0, h - 1.0) as u32); vec3(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0 };
    (0..m.face_count())
        .map(|f| {
            let c = &uv.data[m.face_range(f)];
            let mid = c.iter().sum::<Vec2>() / c.len() as f32;
            (at(mid) + c.iter().map(|p| at(p.lerp(mid, 0.4))).sum::<Vec3>()) / (c.len() + 1) as f32
        })
        .collect()
}
/// How the faces of the mesh look.
pub struct Look {
    /// sRGB; empty when there is no picture
    pub color: Vec<Vec3>,
    /// the colour of bare metal, which grey trousers have as well
    pub gray: Vec<bool>,
    /// what the model says itself, when it has a map of its metal
    pub metal: Option<Vec<bool>>,
}
pub fn look(m: &Mesh, color: &RgbaImage, metal: Option<&Level>) -> Look {
    let color = on_faces(m, color);
    let map = metal.filter(|l| l.mapped()).zip(m.uv_maps.first());
    let metal = map.map(|(l, uv)| (0..m.face_count()).map(|f| { let c = &uv.data[m.face_range(f)]; l.at(c.iter().sum::<Vec2>() / c.len() as f32) > 0.12 }).collect());
    Look { gray: color.iter().map(|c| made::chroma(c.powf(2.2)) < 13.0).collect(), color, metal }
}
/// What was painted, brought onto the faces: the place in `parts` + 1, 0 = nothing. What no picture shows is
/// like what is beside it.
fn painted_faces(m: &Mesh, near: &Near, seen: &[Seen], parts: &[Part], people: bool) -> Vec<usize> {
    const N: usize = 768;
    let r = RenderMesh::from_mesh(m);
    let faces = m.face_count();
    let mut votes = vec![vec![0f32; parts.len() + 1]; faces];
    // the painter gives a breast plate to who has none: what is skin before is no armour. Unless nearly all of it
    // would be: then the hands wear gloves of the same steel
    let skin = seen.first().filter(|_| people).and_then(|v| bodies::skin_of(&v.before));
    for v in seen {
        let w = v.before.width() as usize;
        let mut on: Vec<Vec<bool>> = parts.iter().map(|p| painted(&v.before, &v.after, p.color)).collect();
        if let Some(is) = skin.map(|s| bodies::is_skin(&v.before, s)) {
            let all = on.iter().flatten().filter(|x| **x).count();
            let bare: usize = on.iter().map(|o| o.iter().zip(&is).filter(|(a, b)| **a && **b).count()).sum();
            if bare * 4 < all * 3 {
                on.iter_mut().for_each(|o| o.iter_mut().zip(&is).for_each(|(a, b)| *a &= !b));
            }
        }
        let on: Vec<Vec<bool>> = on.iter().map(|o| calm(o, w, 2)).collect();
        let pts: Vec<Vec3> = r.positions.iter().map(|p| v.eye.project(*p)).collect();
        let (id, _) = likeness::draw(&pts, &r.indices, N);
        for (i, t) in id.iter().enumerate().filter(|x| *x.1 != u32::MAX) {
            let f = r.tri_face[*t as usize] as usize;
            let p = (i / N * w / N) * w + i % N * w / N;
            let k = on.iter().position(|o| o[p]).map_or(0, |k| k + 1);
            // what is seen from the side says little
            let away = m.face_normal_raw(f).normalize_or_zero().dot(v.eye.direction()).max(0.0);
            votes[f][k] += away * away;
        }
    }
    let best = |n: &[f32]| (n.iter().sum::<f32>() > 1e-3).then(|| (0..n.len()).max_by(|a, b| n[*a].total_cmp(&n[*b])).unwrap());
    let mut out: Vec<Option<usize>> = votes.iter().map(|v| best(v)).collect();
    let most = |f: usize, out: &[Option<usize>], own: f32| {
        let mut n = vec![0f32; parts.len() + 1];
        near[f].iter().for_each(|(g, l)| if let Some(k) = out[*g] { n[k] += l });
        if let Some(k) = out[f] {
            n[k] += own * near[f].iter().map(|x| x.1).sum::<f32>();
        }
        best(&n)
    };
    while out.iter().any(|x| x.is_none()) {
        let new: Vec<_> = (0..faces).map(|f| out[f].or_else(|| most(f, &out, 0.0))).collect();
        if new == out {
            break;
        }
        out = new;
    }
    for _ in 0..4 {
        out = (0..faces).map(|f| most(f, &out, 0.3)).collect();
    }
    out.into_iter().map(|x| x.unwrap_or(0)).collect()
}
/// The name of the stiff part that every face belongs to: painted in the pictures, but only where its name fits the
/// place on the body, and every part is one connected thing. `hat`: it is known to wear one; else what is painted
/// as one and is not of steel is hair.
pub fn find(m: &Mesh, seen: &[Seen], kind: Kind, look: &Look, hat: bool) -> Vec<Option<String>> {
    let parts = of(kind);
    let near = neighbours(m);
    let people = kind == Kind::Human;
    let label = painted_faces(m, &near, seen, parts, people);
    let area = |f: &[usize]| f.iter().map(|f| m.face_normal_raw(*f).length()).sum::<f32>();
    let all = area(&(0..m.face_count()).collect::<Vec<_>>());
    if !people {
        let mut out = vec![None; m.face_count()];
        let found: Vec<_> = islands(&near, &label).into_iter().filter(|i| label[i[0]] > 0 && area(i) > all * 0.004).collect();
        // there is one lid; what else was marked is a slip of the brush
        let largest = |k: usize| found.iter().filter(|i| label[i[0]] == k).map(|i| area(i)).fold(0.0, f32::max);
        for i in found.iter().filter(|i| area(i) > 0.1 * largest(label[i[0]])) {
            let name = parts[label[i[0]] - 1].name;
            let name = Some(name.to_string());
            i.iter().for_each(|f| out[*f] = name.clone());
        }
        return out;
    }
    let b = m.bounds();
    let neck = seen.first().and_then(|v| neck(&v.before)).unwrap_or(0.8);
    let at = |f: usize| (m.face_center(f) - vec3(b.center().x, 0.0, b.min.z)) / vec3(b.size().x, 1.0, b.size().z).max(Vec3::splat(1e-9));
    // the front looks to -Y, so the left side is at +X. What sits on both sides are two things
    let sided = |f: usize, k: usize| if k > 0 && parts[k - 1].pair { 2 * k + (at(f).x > 0.0) as usize } else { 2 * k };
    let key: Vec<usize> = (0..label.len()).map(|f| sided(f, label[f])).collect();
    let mut name = vec![0; label.len()];
    for i in islands(&near, &key).into_iter().filter(|i| label[i[0]] > 0) {
        let whole = area(&i).max(1e-12);
        let middle = i.iter().map(|f| at(*f) * m.face_normal_raw(*f).length()).sum::<Vec3>() / whole;
        let share = |is: &[bool]| area(&i.iter().copied().filter(|f| is[*f]).collect::<Vec<_>>()) / whole;
        // leather with rivets has a little metal, cloth has none
        let metal = look.metal.as_ref().map(|is| share(is) > 0.1);
        let steel = share(&look.gray) > 0.5 && metal != Some(false);
        if let Some(k) = placed(parts[label[i[0]] - 1].name, middle, neck, steel, hat).filter(|k| steel || metal == Some(true) || *k == "helmet" || ends(m, &near, look, &i, *k == "shoulder")) {
            let k = parts.iter().position(|p| p.name == k).unwrap() + 1;
            i.iter().for_each(|f| name[*f] = sided(*f, k));
        }
    }
    // a rivet or a shine that was not painted belongs to what is all around it
    let gaps: Vec<_> = islands(&near, &name).into_iter().filter(|i| name[i[0]] == 0 && area(i) < all * 0.02).collect();
    for i in gaps {
        let around: std::collections::BTreeSet<usize> = i.iter().flat_map(|f| &near[*f]).map(|(g, _)| name[*g]).filter(|k| *k > 0).collect();
        let open = i.iter().flat_map(|f| &near[*f]).any(|(g, _)| name[*g] == 0 && !i.contains(g));
        if let (1, false) = (around.len(), open) {
            i.iter().for_each(|f| name[*f] = *around.first().unwrap());
        }
    }
    let mut found: Vec<_> = islands(&near, &name).into_iter().filter(|i| name[i[0]] > 0).map(|i| (area(&i), i)).filter(|i| i.0 > all * 0.004).collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = vec![None; label.len()];
    let mut count: BTreeMap<usize, usize> = BTreeMap::new();
    for (_, i) in found {
        let k = name[i[0]];
        let n = count.entry(k).or_default();
        *n += 1;
        let p = &parts[k / 2 - 1];
        let side = if !p.pair { "" } else if k % 2 == 1 { "_left" } else { "_right" };
        let more = if *n > 1 { format!("_{n}") } else { String::new() };
        i.iter().for_each(|f| out[*f] = Some(format!("{}{side}{more}", p.name)));
    }
    out
}
/// Does a painted piece end where the model looks different? The painter dresses whoever wears no armour in some; a
/// guard has an edge towards the body, a trouser leg goes on above it as it is. `down`: that edge is the lower one.
fn ends(m: &Mesh, near: &Near, look: &Look, piece: &[usize], down: bool) -> bool {
    if look.color.is_empty() {
        return true;
    }
    let tall = m.bounds().size().z;
    let own: std::collections::HashSet<usize> = piece.iter().copied().collect();
    let middle = piece.iter().map(|f| m.face_center(*f).z).sum::<f32>() / piece.len() as f32;
    let rim: Vec<usize> = piece.iter().copied().filter(|f| (m.face_center(*f).z < middle) == down && near[*f].iter().any(|(g, _)| !own.contains(g))).collect();
    // the mean colour near the edge; close to it the paint may have run over
    let beside = |inside: bool| {
        let (mut open, mut seen) = (rim.iter().map(|f| (*f, *f)).collect::<Vec<_>>(), std::collections::HashSet::<usize>::new());
        let (mut sum, mut all) = (Vec3::ZERO, 0.0);
        while let Some((f, start)) = open.pop() {
            for (g, _) in near[f].iter().filter(|(g, _)| own.contains(g) == inside) {
                let far = m.face_center(*g).distance(m.face_center(start));
                if far < 0.07 * tall && seen.insert(*g) {
                    open.push((*g, start));
                    if far > 0.015 * tall {
                        let a = m.face_normal_raw(*g).length();
                        (sum, all) = (sum + look.color[*g] * a, all + a);
                    }
                }
            }
        }
        (all > 0.0).then(|| sum / all)
    };
    match (beside(true), beside(false)) {
        (Some(a), Some(b)) => a.distance(b) > EDGE,
        // a piece of its own
        _ => true,
    }
}
/// So much (sRGB) differs the colour on both sides of the edge of a guard.
const EDGE: f32 = 0.12;
/// How high the neck is, 0 = ground, 1 = top.
fn neck(front: &RgbaImage) -> Option<f32> {
    let h = genga_gen::faces::head(front)?;
    let there = |y: &u32| (0..front.width()).any(|x| front.get_pixel(x, *y)[3] > 128);
    let end = (0..front.height()).rev().find(there)? as f32 / front.height() as f32;
    Some((end - h.hi.y) / (end - h.lo.y).max(1e-6))
}
/// What a painted piece is by its place: its middle in parts of the body's width and height, 0 = the axis and the
/// ground. The painter mixes up neighbouring colours and paints belts and ears too; what fits no place is nothing.
fn placed(painted: &str, middle: Vec3, neck: f32, steel: bool, hat: bool) -> Option<&'static str> {
    let (out, high) = (middle.x.abs(), middle.z);
    match painted {
        "helmet" => ((steel || hat) && high > neck + (1.0 - neck) * 0.35).then_some("helmet"),
        // leather straps and a waistcoat bend
        "chest" => (steel && out < 0.08 && high < neck && high > neck * 0.55).then_some("chest"),
        _ if high < 0.3 => (out > 0.03).then_some("shin"),
        _ if out < 0.1 || high > neck + 0.06 || high < neck * 0.45 => None,
        "shoulder" if high > neck * 0.8 => Some("shoulder"),
        "forearm" if high < neck * 0.92 => Some("forearm"),
        _ => Some(if high > neck * 0.86 { "shoulder" } else { "forearm" }),
    }
}
type Near = Vec<Vec<(usize, f32)>>;
/// The faces beside each face, with the length of the edge between them.
fn neighbours(m: &Mesh) -> Near {
    let mut of: std::collections::HashMap<(u32, u32), Vec<usize>> = Default::default();
    for f in 0..m.face_count() {
        let v = m.face_verts(f);
        (0..v.len()).for_each(|i| { let (a, b) = (v[i], v[(i + 1) % v.len()]); of.entry((a.min(b), a.max(b))).or_default().push(f) });
    }
    let mut out = vec![vec![]; m.face_count()];
    for ((a, b), f) in of {
        let l = m.positions[a as usize].distance(m.positions[b as usize]);
        f.iter().for_each(|x| f.iter().filter(|y| *y != x).for_each(|y| out[*x].push((*y, l))));
    }
    out.iter_mut().for_each(|v| v.sort_by_key(|x| x.0));
    out
}
/// Connected faces with the same label.
fn islands(near: &Near, label: &[usize]) -> Vec<Vec<usize>> {
    let mut seen = vec![false; label.len()];
    let mut out = vec![];
    for f in 0..label.len() {
        if seen[f] {
            continue;
        }
        let (mut all, mut i) = (vec![f], 0);
        seen[f] = true;
        while i < all.len() {
            for (g, _) in &near[all[i]] {
                if !seen[*g] && label[*g] == label[f] {
                    seen[*g] = true;
                    all.push(*g);
                }
            }
            i += 1;
        }
        out.push(all);
    }
    out
}
/// Write the parts into the mesh as vertex groups "stiff.helmet", "stiff.shoulder_left"; a point between two
/// parts belongs to the one that has more of its faces. Gives the names with their number of faces.
pub fn store(m: &mut Mesh, names: &[Option<String>]) -> BTreeMap<String, usize> {
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    names.iter().flatten().for_each(|n| *count.entry(format!("stiff.{n}")).or_default() += 1);
    let first = m.vertex_groups.len() as u32;
    m.vertex_groups.extend(count.keys().cloned());
    let mut votes = vec![BTreeMap::<Option<u32>, usize>::new(); m.positions.len()];
    for f in 0..m.face_count() {
        let g = names[f].as_ref().map(|n| first + count.keys().position(|k| k[6..] == *n).unwrap() as u32);
        m.face_verts(f).iter().for_each(|v| *votes[*v as usize].entry(g).or_default() += 1);
    }
    let mut rows = m.deform.to_rows(m.positions.len());
    for (row, v) in rows.iter_mut().zip(votes) {
        if let Some((Some(group), _)) = v.into_iter().max_by_key(|x| x.1) {
            row.push(VertWeight { group, weight: 1.0 });
        }
    }
    m.deform = Deform::from_rows(&rows);
    count
}
