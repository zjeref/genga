//! Hard parts: armour, helmets, buckles, held things. Each follows one bone whole, so that no edge of it changes its length.

use super::*;
use crate::domains::anim::{FREE, Weights};
use genga_geo::parts::{Parts, parts};

/// The bone that a part moves with: fingers go with the hand, toes with the foot.
fn main_bone(a: &Armature, i: u32) -> u32 {
    let mut i = i as usize;
    loop {
        let n = a.bones.get_index(i).unwrap().0;
        let small = ["Thumb", "Index", "Middle", "Ring", "Little", "Toes", "Eye", "Jaw", "toes", "fingers", "jaw"].iter().any(|f| n.contains(f));
        match a.bones[i].parent.as_ref().and_then(|p| a.bones.get_index_of(p)).filter(|_| small) {
            Some(p) => i = p,
            None => return i as u32,
        }
    }
}
/// Bones that hold armour together as one: a breastplate lies over the whole spine, a shoulder plate over two bones.
fn place(bone: &str) -> &str {
    match bone {
        "Hips" | "Spine" | "Chest" | "UpperChest" => "trunk",
        "Neck" | "Head" => "head",
        "LeftShoulder" | "LeftUpperArm" => "left shoulder",
        "RightShoulder" | "RightUpperArm" => "right shoulder",
        b => b,
    }
}
/// Can a part with this name sit at this bone? A name that says nothing fits everywhere.
fn belongs(name: &str, bone: &str) -> bool {
    const WHERE: [(&[&str], &[&str]); 8] = [
        (&["helm", "hat", "hood", "crown", "mask", "visor"], &["Head", "Neck"]),
        (&["shoulder", "pauldron", "spaulder"], &["Shoulder", "UpperArm", "Chest"]),
        (&["bracer", "vambrace", "forearm", "wrist", "cuff", "gauntlet", "glove"], &["LowerArm", "Hand"]),
        (&["elbow"], &["UpperArm", "LowerArm"]),
        (&["shin", "greave", "knee"], &["LowerLeg", "UpperLeg"]),
        (&["thigh", "cuisse"], &["UpperLeg", "Hips"]),
        (&["boot", "shoe", "sandal"], &["Foot", "LowerLeg"]),
        (&["breast", "chest", "cuirass", "belt", "buckle"], &["Hips", "Spine", "Chest"]),
    ];
    let name = name.to_lowercase();
    let known: Vec<_> = WHERE.iter().filter(|w| w.0.iter().any(|k| name.contains(k))).collect();
    known.is_empty() || known.iter().any(|w| w.1.iter().any(|b| bone.contains(b)))
}
/// Grey like steel: hardly any colour, neither black nor white.
pub(super) fn steel(c: Vec3) -> bool {
    let (hi, lo) = (c.max_element(), c.min_element());
    (0.2..0.93).contains(&hi) && (hi - lo) / hi < 0.2
}

/// A hard part on one of the objects.
pub(super) struct Plate {
    pub object: usize,
    /// of that object
    pub faces: Vec<u32>,
    pub bone: u32,
    /// the skin around it follows other bones as well
    pub moves: bool,
    /// the vertex group that marks it
    pub group: String,
}

/// Write the vertex groups of the hard parts; marks that were not used go away. For each object and vertex the bone that
/// holds it whole, or [`FREE`].
pub(super) fn mark(s: &mut Session, job: &Job, plates: &[Plate]) -> Result<Vec<Vec<u32>>> {
    let mut out = vec![];
    for (k, n) in job.objects.iter().enumerate() {
        let own: Vec<&Plate> = plates.iter().filter(|p| p.object == k).collect();
        let m = s.doc.mesh_of(n)?;
        let mut hold = vec![FREE; m.vert_count()];
        let unused: Vec<bool> = m.vertex_groups.iter().map(|g| g.starts_with("stiff.") && !own.iter().any(|p| p.group == *g)).collect();
        if !matches!(job.stiff, Stiff::Found(false)) && unused.contains(&true) {
            let m = s.doc.mesh_of_mut(n)?;
            let new: Vec<Option<u32>> = { let mut k = 0; unused.iter().map(|u| (!u).then(|| { k += 1; k - 1 })).collect() };
            let rows: Vec<Vec<VertWeight>> = m.deform.to_rows(m.vert_count()).into_iter().map(|r| r.into_iter().filter_map(|w| Some(VertWeight { group: new[w.group as usize]?, ..w })).collect()).collect();
            let mut keep = unused.iter();
            m.vertex_groups.retain(|_| !keep.next().unwrap());
            m.deform = Deform::from_rows(&rows);
        }
        if !own.is_empty() {
            let m = s.doc.mesh_of_mut(n)?;
            let mut rows = m.deform.to_rows(m.vert_count());
            let mut names = m.vertex_groups.clone();
            let groups: Vec<u32> = own.iter().map(|p| names.iter().position(|g| *g == p.group).unwrap_or_else(|| { names.push(p.group.clone()); names.len() - 1 }) as u32).collect();
            // marked skin that belongs to no plate bends like the rest
            rows.iter_mut().for_each(|r| r.retain(|w| !groups.contains(&w.group)));
            for (p, g) in own.iter().zip(&groups) {
                for v in p.faces.iter().flat_map(|f| m.face_verts(*f as usize)).map(|v| *v as usize) {
                    if hold[v] != FREE { continue; }
                    hold[v] = p.bone;
                    rows[v].push(VertWeight { group: *g, weight: 1.0 });
                }
            }
            m.vertex_groups = names;
            m.deform = Deform::from_rows(&rows);
        }
        out.push(hold);
    }
    Ok(out)
}

/// The hard parts, and the list of them for the answer.
pub(super) fn plates(s: &Session, job: &Job, w: &Whole, a: &Armature, soft: &[Weights], to_rig: Affine3A, human: bool) -> Result<(Vec<Plate>, Vec<Value>, Vec<String>)> {
    if matches!(job.stiff, Stiff::Found(false)) {
        return Ok((vec![], vec![], vec![]));
    }
    let marked: Vec<String> = job.objects.iter().flat_map(|n| s.doc.mesh_of(n).into_iter().flat_map(|m| m.vertex_groups.iter().filter(|g| g.starts_with("stiff.")).cloned().collect::<Vec<_>>())).collect::<IndexSet<_>>().into_iter().collect();
    // a mark that covers half of the model is a mistake of whoever made it
    let cover = |name: &String| -> f32 {
        let (mut on, mut all) = (0.0, 1e-20);
        for n in &job.objects {
            let Ok(m) = s.doc.mesh_of(n) else { continue };
            let g = m.vertex_groups.iter().position(|g| g == name);
            for f in 0..m.face_count() {
                let k = m.face_normal_raw(f).length();
                all += k;
                if g.is_some_and(|g| m.face_verts(f).iter().all(|v| m.deform.weight(*v as usize, g as u32) > 0.5)) { on += k }
            }
        }
        on / all
    };
    // and one without a face is left over: the helmet went with the old head when the figure got a new one
    let marked: Vec<(f32, String)> = marked.into_iter().map(|n| (cover(&n), n)).filter(|(k, _)| *k > 0.0).collect();
    let (wrong, marked): (Vec<_>, Vec<_>) = marked.into_iter().partition(|(k, _)| *k > 0.5);
    let [wrong, marked] = [wrong, marked].map(|l| l.into_iter().map(|(_, n)| n).collect::<Vec<String>>());
    let by_name = match &job.stiff {
        Stiff::Named(n) => Some(n),
        Stiff::Found(_) if !marked.is_empty() => Some(&marked),
        _ => None,
    };
    let m = &w.mesh;
    let area: Vec<f32> = (0..m.face_count()).map(|f| m.face_normal_raw(f).length() * 0.5).collect();
    let total: f32 = area.iter().sum::<f32>().max(1e-20);
    let row = |v: u32| {
        let o = w.start.partition_point(|s| s[0] <= v as usize) - 1;
        (o, v as usize - w.start[o][0])
    };
    let mut names: Vec<&str> = vec![];
    let mut list: Vec<Vec<u32>> = match by_name {
        Some(n) => {
            let mut out = vec![];
            for name in n {
                let faces = named(s, job, w, name)?;
                names.extend(faces.iter().map(|_| name.trim_start_matches("stiff.")));
                out.extend(faces);
            }
            out
        }
        // fur and scales have small patches of another colour as well: only people wear armour
        None if !human && !a.bones.contains_key("pot") && w.metal.iter().all(|k| *k < 0.5) => vec![],
        None => parts(m, &Parts { most: 80, least: 0.0015, apart: 0.25 }, Some(&w.color)).into_iter().map(|p| p.faces).collect(),
    };
    let mut owner = vec![usize::MAX; m.face_count()];
    list.iter().enumerate().for_each(|(i, p)| p.iter().for_each(|f| owner[*f as usize] = i));
    // a model of one colour says nothing by it
    let plain = plain(&w.color, &area);
    let mut notes: Vec<String> = wrong.iter().map(|n| format!("the vertex group \"{n}\" covers more than half of the model and was not used")).collect();
    // how much of a part follows each bone, and how much lies in a hand
    let shares = |p: &[u32]| {
        let (mut share, mut held) = (IndexMap::<u32, f32>::new(), 0.0);
        for f in p {
            let v = m.face_verts(*f as usize);
            let k = area[*f as usize] / v.len() as f32;
            for x in v {
                let (o, x) = row(*x);
                held += soft[o].held[x] as u32 as f32 * k;
                soft[o].rows[x].iter().for_each(|(b, w)| *share.entry(main_bone(a, *b)).or_default() += w * k);
            }
        }
        (share, held)
    };
    let here = |x: u32, y: u32| { let of = |b: u32| place(a.bones.get_index(b as usize).unwrap().0); of(x) == of(y) };
    let mut sure = usize::MAX;
    if by_name == Some(&marked) && human {
        // whoever made the marks may be wrong: a hard part never reaches over a joint, and a shoulder plate is not at the foot
        let name_of = |b: u32| a.bones.get_index(b as usize).unwrap().0.as_str();
        let fits = |p: &[u32], name: &str| {
            let (share, _) = shares(p);
            let Some((bone, _)) = share.iter().max_by(|a, b| a.1.total_cmp(b.1)) else { return false };
            share.iter().filter(|s| here(*s.0, *bone)).map(|s| s.1).sum::<f32>() > 0.6 * share.values().sum::<f32>() && belongs(name, name_of(*bone))
        };
        // where a mark runs over onto the skin beside the plate it is wrong: another part of the body and another colour
        for p in &mut list {
            let Some((bone, _)) = shares(p).0.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
            let pull = |f: u32| { let v = m.face_verts(f as usize); v.iter().map(|x| { let (o, x) = row(*x); soft[o].rows[x].iter().filter(|r| here(main_bone(a, r.0), bone)).map(|r| r.1).sum::<f32>() }).sum::<f32>() / v.len() as f32 };
            let (color, size) = p.iter().filter(|f| pull(**f) > 0.5).fold((Vec3::ZERO, 1e-20), |s, f| (s.0 + w.color[*f as usize] * area[*f as usize], s.1 + area[*f as usize]));
            // on a plate of steel only steel is hard
            let iron = !cloth(w, &area, p) && p.iter().filter(|f| steel(w.color[**f as usize])).map(|f| area[*f as usize]).sum::<f32>() > 0.35 * p.iter().map(|f| area[*f as usize]).sum::<f32>();
            p.retain(|f| if iron { grey(w.color[*f as usize]) || pull(*f) > 0.9 && w.color[*f as usize].distance(color / size) < 0.25 } else { pull(*f) > 0.3 || w.color[*f as usize].distance(color / size) < 0.25 });
        }
        let good: Vec<bool> = list.iter().zip(&names).map(|(p, n)| fits(p, n)).collect();
        let bad: IndexSet<&str> = names.iter().zip(&good).filter(|g| !g.1).map(|g| *g.0).collect();
        // a few stray faces are nobody's fault: say it only when a good part of a mark was not used
        let size = |p: &Vec<u32>| p.iter().map(|f| area[*f as usize]).sum::<f32>();
        let told: Vec<String> = bad.iter().filter(|n| {
            let (mut off, mut all) = (0.0, 1e-20);
            for ((p, k), g) in list.iter().zip(&names).zip(&good) { if k == *n { all += size(p); if !g { off += size(p) } } }
            off > 0.25 * all
        }).map(|n| format!("\"stiff.{n}\"")).collect();
        if !told.is_empty() { notes.push(format!("found by their look instead of the marks: {}", told.join(", "))); }
        let mixed = !bad.is_empty();
        let mut keep = good.iter();
        list.retain(|_| *keep.next().unwrap());
        let mut keep = good.iter();
        names.retain(|_| *keep.next().unwrap());
        let own = |list: &[Vec<u32>]| { let mut o = vec![usize::MAX; m.face_count()]; list.iter().enumerate().for_each(|(i, p)| p.iter().for_each(|f| o[*f as usize] = i)); o };
        owner = own(&list);
        if !plain {
            let first = list.clone();
            grow(m, w, &area, &mut list, &mut owner);
            // steel that touches steel may lead over a joint as well
            for i in 0..list.len() { if !fits(&list[i], names[i]) { list[i] = first[i].clone(); } }
            owner = own(&list);
        }
        if mixed {
            sure = list.len();
            list.extend(parts(m, &Parts { most: 80, least: 0.0015, apart: 0.25 }, Some(&w.color)).into_iter().map(|p| p.faces.into_iter().filter(|f| owner[*f as usize] == usize::MAX).collect::<Vec<u32>>()).filter(|p| !p.is_empty()));
            owner = own(&list);
        }
    } else if by_name == Some(&marked) && !plain {
        grow(m, w, &area, &mut list, &mut owner);
    }
    let asked: Option<Vec<usize>> = match &job.stiff {
        Stiff::At(points) => Some(points.iter().map(|p| {
            let size = w.bounds().size().length();
            w.bvh.nearest(Vec3::from(*p), size * 0.1).map(|h| owner[h.face as usize]).ok_or_else(|| Error::invalid(format!("there is no surface near {p:?} of `stiff`; the model spans {:?} to {:?}", w.bounds().min.to_array(), w.bounds().max.to_array())))
        }).collect::<Result<_>>()?),
        _ => by_name.map(|_| (0..list.len()).collect()),
    };
    let size: Vec<f32> = list.iter().map(|p| p.iter().map(|f| area[*f as usize]).sum::<f32>().max(1e-20)).collect();
    let colors: Vec<Vec3> = list.iter().zip(&size).map(|(p, s)| p.iter().map(|f| w.color[*f as usize] * area[*f as usize]).sum::<Vec3>() / *s).collect();
    let mut around: Vec<Vec<usize>> = vec![vec![]; list.len()];
    let t = genga_geo::topo::Topo::new(m);
    for e in 0..m.edge_count() as u32 {
        let f: Vec<usize> = t.edge_faces(e).map(|f| owner[f as usize]).collect();
        if let [a, b] = f[..] && a != b && a != usize::MAX && b != usize::MAX {
            around[a].push(b);
            around[b].push(a);
        }
    }
    let is_pot = |b: u32| a.bones.get_index(b as usize).is_some_and(|b| b.0 == "pot");
    let mut hard: Vec<(f32, u32, usize)> = vec![];
    for (i, p) in list.iter().enumerate() {
        let (share, held) = shares(p);
        let Some(bone) = share.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|b| *b.0) else { continue };
        // a buckle lies over hips and spine and is still in one place
        let most = share.iter().filter(|s| here(*s.0, bone)).map(|s| s.1).sum::<f32>() / size[i];
        let metal = p.iter().map(|f| w.metal[*f as usize] * area[*f as usize]).sum::<f32>() / size[i] > 0.5;
        let cloth = cloth(w, &area, p);
        // a buckle looks different from what it sits on; black is the shadow between two layers
        let differs = around[i].iter().max_by(|a, b| size[**a].total_cmp(&size[**b])).is_none_or(|n| colors[*n].distance(colors[i]) > 0.25) && colors[i].max_element() > 0.04;
        let is = match &asked {
            Some(l) if i < sure => l.contains(&i),
            _ if !human => metal && most > 0.4 || is_pot(bone) && most > 0.5,
            _ => held / size[i] > 0.6 || metal && most > 0.4 || !plain && !cloth && steel(colors[i]) && most > 0.55 || size[i] < 0.012 * total && most > 0.6 && differs,
        };
        if is {
            hard.push((size[i], bone, i));
        }
    }
    hard.sort_by(|a, b| b.0.total_cmp(&a.0));
    // the skin in the shadow of a guard is as grey as the guard and gets its mark, down into the hand: that has to bend
    if by_name == Some(&marked) {
        let light = |i: usize| colors[i].max_element();
        let first: IndexMap<&str, (u32, usize)> = hard.iter().rev().filter_map(|h| Some((*names.get(h.2)?, (h.1, h.2)))).collect();
        hard.retain(|(_, bone, i)| names.get(*i).is_none_or(|n| { let (b, k) = first[n]; here(b, *bone) || light(*i) > 0.6 * light(k) }));
    }
    // plates that touch in one place move as one, with the bone of the largest: a breastplate does not open at the waist
    let mut done = vec![false; hard.len()];
    let nth: IndexMap<usize, usize> = hard.iter().enumerate().map(|(k, h)| (h.2, k)).collect();
    for first in 0..hard.len() {
        let mut open = vec![first];
        while let Some(k) = open.pop() {
            if std::mem::replace(&mut done[k], true) { continue; }
            let bone = hard[first].1;
            hard[k].1 = bone;
            open.extend(around[hard[k].2].iter().filter_map(|o| nth.get(o)).filter(|o| !done[**o] && here(hard[**o].1, bone)));
        }
    }
    // a cap on the knee or elbow goes with the side of the joint where its middle is: then no gap opens to the guard
    for (_, bone, i) in hard.iter_mut() {
        let name = a.bones.get_index(*bone as usize).unwrap().0;
        let center = to_rig.transform_point3(list[*i].iter().map(|f| m.face_center(*f as usize) * area[*f as usize]).sum::<Vec3>() / size[*i]);
        let next = a.bones.iter().position(|(n, b)| b.parent.as_deref() == Some(name) && ["LowerLeg", "LowerArm", "shin", "forearm"].iter().any(|k| n.contains(k)) && {
            let along = (b.tail - b.head) / b.length().max(1e-6);
            (0.0..b.length()).contains(&(center - b.head).dot(along))
        });
        if let Some(b) = next { *bone = b as u32; }
    }
    let mut bone_of = vec![FREE; m.face_count()];
    for (_, bone, i) in &hard {
        list[*i].iter().for_each(|f| bone_of[*f as usize] = *bone);
    }
    let mut out: Vec<Plate> = vec![];
    let object_of = |f: u32| w.start.partition_point(|s| s[1] <= f as usize) - 1;
    for (_, bone, i) in &hard {
        // how much the skin at the rim follows this bone
        let (mut own, mut all, mut other) = (0.0, 0.0, false);
        for f in &list[*i] {
            for c in m.face_range(*f as usize) {
                for o in t.edge_faces(m.corner_edges[c]).filter(|o| bone_of[*o as usize] != *bone) {
                    other |= bone_of[o as usize] != FREE;
                    for v in m.edges[m.corner_edges[c] as usize] {
                        let (o, v) = row(v);
                        soft[o].rows[v].iter().for_each(|(b, x)| { all += x; if main_bone(a, *b) == *bone { own += x } });
                    }
                }
            }
        }
        // nothing moves against a pot: it needs no skin below
        let moves = !is_pot(*bone) && (other || own < 0.9 * all);
        let group = names.get(*i).map_or_else(|| format!("stiff.{}", a.bones.get_index(*bone as usize).unwrap().0), |n| format!("stiff.{n}"));
        for k in 0..job.objects.len() {
            let faces: Vec<u32> = list[*i].iter().filter(|f| object_of(**f) == k).map(|f| f - w.start[k][1] as u32).collect();
            if faces.is_empty() { continue; }
            // neighbours on the same bone are one shell
            match out.iter_mut().find(|p| p.object == k && p.group == group && p.bone == *bone) {
                Some(p) => { p.faces.extend(faces); p.moves |= moves }
                None => out.push(Plate { object: k, faces, bone: *bone, moves, group: group.clone() }),
            }
        }
    }
    let said = hard.iter().filter(|h| h.0 > 0.002 * total).map(|(size, bone, i)| {
        let c = list[*i].iter().map(|f| m.face_center(*f as usize) * area[*f as usize]).sum::<Vec3>() / *size;
        let mut v = json!({ "bone": a.bones.get_index(*bone as usize).unwrap().0, "at": xyz(c), "share_of_surface": num(size / total) });
        if let Some(n) = names.get(*i) {
            v["name"] = json!(n);
        }
        v
    }).collect();
    Ok((out, said, notes))
}

/// Does nearly everything have the same colour?
fn plain(color: &[Vec3], area: &[f32]) -> bool {
    let all = area.iter().sum::<f32>().max(1e-20);
    let mean = color.iter().zip(area).map(|(c, a)| *c * *a).sum::<Vec3>() / all;
    color.iter().zip(area).filter(|(c, _)| c.distance(mean) > 0.05).map(|(_, a)| a).sum::<f32>() < 0.03 * all
}
/// Is there no metal in a part, as its material says? Then it is grey cloth, and no steel.
fn cloth(w: &Whole, area: &[f32], part: &[u32]) -> bool {
    let of = |f: &u32| area[*f as usize];
    part.iter().filter(|f| w.cloth[**f as usize]).map(of).sum::<f32>() > 0.9 * part.iter().map(of).sum::<f32>()
}
fn grey(c: Vec3) -> bool {
    c.max_element() > 0.04 && (c.max_element() - c.min_element()) / c.max_element() < 0.25
}
/// Marks from pictures miss what the pictures did not show: steel that goes on belongs to the plate, and so does
/// a small gap in it.
fn grow(m: &Mesh, w: &Whole, area: &[f32], list: &mut [Vec<u32>], owner: &mut [usize]) {
    let t = genga_geo::topo::Topo::new(m);
    let near = |f: u32| m.face_range(f as usize).flat_map(|c| t.edge_faces(m.corner_edges[c]).collect::<Vec<_>>()).filter(move |o| *o != f).collect::<Vec<u32>>();
    let mean: Vec<Vec3> = list.iter().map(|p| p.iter().map(|f| w.color[*f as usize] * area[*f as usize]).sum::<Vec3>() / p.iter().map(|f| area[*f as usize]).sum::<f32>().max(1e-20)).collect();
    let hard: Vec<bool> = list.iter().zip(&mean).map(|(p, c)| steel(*c) && !cloth(w, area, p)).collect();
    let mut todo: std::collections::VecDeque<u32> = list.iter().flatten().copied().collect();
    while let Some(f) = todo.pop_front() {
        let i = owner[f as usize];
        if !hard[i] { continue; }
        for o in near(f) {
            // the back of a plate lies in the dark: grey is enough there
            let c = w.color[o as usize];
            if owner[o as usize] == usize::MAX && grey(c) && c.distance(mean[i]) < 0.6 {
                owner[o as usize] = i;
                list[i].push(o);
                todo.push_back(o);
            }
        }
    }
    // a shell of its own that lies against a plate, as the back of a shin guard
    let owned: Vec<u32> = (0..m.face_count() as u32).filter(|f| owner[*f as usize] != usize::MAX && hard[owner[*f as usize]]).collect();
    if !owned.is_empty() {
        let free = |f: u32| owner[f as usize] == usize::MAX && grey(w.color[f as usize]);
        let (id, n) = genga_geo::topo::face_islands(&t, |e| t.edge_faces(e).all(free));
        let near_to = m.bounds().size().max_element() * 0.02;
        let tree = MeshBvh::new(&genga_geo::edit::extract(m, &owned, &[], &[]));
        let mut touch: Vec<IndexMap<usize, usize>> = vec![IndexMap::new(); n];
        let (mut count, mut size) = (vec![0usize; n], vec![0.0f32; n]);
        for f in (0..m.face_count() as u32).filter(|f| free(*f)) {
            let k = id[f as usize] as usize;
            count[k] += 1;
            size[k] += area[f as usize];
            if let Some(h) = tree.nearest(m.face_center(f as usize), near_to) { *touch[k].entry(owner[owned[h.face as usize] as usize]).or_default() += 1; }
        }
        let total: f32 = area.iter().sum();
        let goes: Vec<Option<usize>> = (0..n).map(|k| touch[k].iter().max_by_key(|t| t.1).filter(|t| t.1 * 8 > count[k] && size[k] > 2e-4 * total && size[k] < 0.05 * total).map(|t| *t.0)).collect();
        let new: Vec<(u32, usize)> = (0..m.face_count() as u32).filter(|f| free(*f)).filter_map(|f| Some((f, goes[id[f as usize] as usize]?))).collect();
        for (f, i) in new {
            owner[f as usize] = i;
            list[i].push(f);
        }
    }
    let (id, n) = genga_geo::topo::face_islands(&t, |e| t.edge_faces(e).all(|f| owner[f as usize] == usize::MAX));
    let mut size = vec![0.0; n];
    let mut beside: Vec<IndexSet<usize>> = vec![IndexSet::new(); n];
    let total: f32 = area.iter().sum();
    for f in (0..m.face_count()).filter(|f| owner[*f] == usize::MAX) {
        size[id[f] as usize] += area[f];
        for o in near(f as u32) { if owner[o as usize] != usize::MAX { beside[id[f] as usize].insert(owner[o as usize]); } }
    }
    for f in 0..m.face_count() {
        let k = id[f] as usize;
        if owner[f] == usize::MAX && size[k] < 0.002 * total && beside[k].len() == 1 {
            owner[f] = beside[k][0];
            list[owner[f]].push(f as u32);
        }
    }
}

/// The faces of an object, material or vertex group; every connected piece is a part.
fn named(s: &Session, job: &Job, w: &Whole, name: &str) -> Result<Vec<Vec<u32>>> {
    let mut faces: Vec<u32> = vec![];
    let mut known: IndexSet<String> = IndexSet::new();
    for (k, n) in job.objects.iter().enumerate() {
        let (o, m) = (s.doc.object(n)?, s.doc.mesh_of(n)?);
        let first = w.start[k][1] as u32;
        let slot = |i: usize| o.materials.get(i).cloned().flatten().or(m.materials.get(i).cloned().flatten());
        known.insert(n.clone());
        known.extend(m.vertex_groups.iter().cloned());
        known.extend((0..o.materials.len().max(m.materials.len())).filter_map(slot));
        let group = m.vertex_groups.iter().position(|g| g == name);
        let inside = |f: &usize| n == name || slot(m.material_of(*f) as usize).as_deref() == Some(name) || group.is_some_and(|g| m.face_verts(*f).iter().all(|v| m.deform.weight(*v as usize, g as u32) > 0.5));
        faces.extend((0..m.face_count()).filter(inside).map(|f| f as u32 + first));
    }
    if faces.is_empty() {
        return Err(Error::not_found("object, material or vertex group", name, known.iter().map(|k| &**k)));
    }
    // a pair of shoulder plates in one group are two parts
    let edges = faces.iter().flat_map(|f| { let v = w.mesh.face_verts(*f as usize); v.iter().zip(v.iter().cycle().skip(1)).map(|(a, b)| (*a, *b)) });
    let piece = crate::domains::anim::pieces(w.mesh.vert_count(), edges);
    let mut by: IndexMap<u32, Vec<u32>> = IndexMap::new();
    faces.iter().for_each(|f| by.entry(piece[w.mesh.face_verts(*f as usize)[0] as usize]).or_default().push(*f));
    Ok(by.into_values().collect())
}
