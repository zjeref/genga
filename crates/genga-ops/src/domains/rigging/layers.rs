//! Models made from pictures are one skin around everything. Here hands that touch the belt are cut free, armour is
//! lifted off the skin, and cloth that hangs gets its weights.

use super::*;
use crate::domains::anim::Weights;
use genga_geo::{edit, topo::Topo};
use rayon::prelude::*;
use std::collections::{BinaryHeap, HashMap};

/// What a bone belongs to: 0 trunk, 1 head, 2 and 3 arms or front legs, 4 and 5 legs, 6 tail; and whether it is
/// the far part of it (forearm, shin; for the trunk: the hips).
pub(super) type Zone = (u8, bool);

pub(super) fn zone(bone: &str) -> Zone {
    let right = bone.starts_with("Right") || bone.ends_with(".R");
    let low = bone.to_lowercase();
    let has = |l: &[&str]| l.iter().any(|k| low.contains(k));
    if has(&["head", "eye", "jaw", "ear."]) { (1, false) }
    else if has(&["shoulder"]) { (0, false) }
    else if has(&["upperarm"]) { (2 + right as u8, false) }
    else if has(&["lowerarm", "forearm", "hand", "finger", "thumb", "index", "middle", "ring", "little"]) { (2 + right as u8, true) }
    else if has(&["upperleg", "thigh"]) { (4 + right as u8, false) }
    else if has(&["lowerleg", "shin", "foot", "toes"]) { (4 + right as u8, true) }
    else if has(&["tail"]) { (6, false) }
    else { (0, has(&["hips"])) }
}
/// Do these two hang together in a living body?
pub(super) fn joined(a: Zone, b: Zone, beast: bool) -> bool {
    let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    match (a.0, b.0) {
        (x, y) if x == y => true,
        (0, 1) | (0, 6) => true,
        (0, 2 | 3) => !b.1 && (beast || !a.1),
        (0, 4 | 5) => !b.1,
        (2, 3) => beast && !a.1 && !b.1,
        (4, 5) => !a.1 && !b.1,
        (4 | 5, 6) => !a.1,
        _ => false,
    }
}

/// Where parts of the body hang together. An arm meets the trunk at the shoulder and the head at the neck; a sleeve
/// that touches the ribs or a chin on the chest only lies there.
#[derive(Clone)]
pub(super) struct Anatomy {
    beast: bool,
    /// a zone, and how far from this line it may meet the trunk
    gates: Vec<(u8, Vec3, Vec3, f32)>,
}
impl Anatomy {
    pub(super) fn of(a: &Armature, beast: bool) -> Anatomy {
        let mut gates = vec![];
        if let (false, Some(l), Some(r)) = (beast, a.bones.get("LeftUpperArm"), a.bones.get("RightUpperArm")) {
            if let Some(n) = a.bones.get("Neck") { gates.push((1, n.head, n.tail, 0.3 * l.head.distance(r.head))); }
            gates.extend([(2, l), (3, r)].map(|(k, b)| (k, b.head, b.head, 0.6 * b.length())));
        }
        Anatomy { beast, gates }
    }
    /// Can they hang together at all?
    pub(super) fn joined(&self, a: Zone, b: Zone) -> bool { joined(a, b, self.beast) }
    /// Do they hang together at this place?
    pub(super) fn meet(&self, a: Zone, b: Zone, p: Vec3) -> bool {
        a == b || joined(a, b, self.beast) && (a.0 != 0 && b.0 != 0 || self.gates.iter().all(|(k, from, to, r)| {
            let d = *to - *from;
            a.0.max(b.0) != *k || p.distance(*from + d * ((p - *from).dot(d) / d.length_squared().max(1e-12)).clamp(0.0, 1.0)) < *r
        }))
    }
}
/// For each object the zones of the faces around each vertex, and the faces that close the cuts.
pub(super) struct Zones {
    pub(super) of: Vec<Vec<Vec<Zone>>>,
    lids: Vec<Vec<u32>>,
}
impl Zones {
    /// The zone that the corners of a triangle have in common.
    pub(super) fn face(&self, k: usize, t: &[u32; 3]) -> Option<Zone> {
        let of = |i: usize| &self.of[k][t[i] as usize];
        of(0).iter().find(|z| of(1).contains(z) && of(2).contains(z)).copied()
    }
    /// Can a vertex at this place follow what lies in a cell of this zone?
    pub(super) fn may(&self, k: usize, v: usize, cell: Option<Zone>, p: Vec3, body: &Anatomy) -> bool {
        let of = &self.of[k][v];
        cell.is_none_or(|c| of.is_empty() || of.iter().any(|z| body.meet(*z, c, p)))
    }
}

/// Where forearm and belt or both feet were made as one surface: cut along the crease between them and close both
/// sides. Says how many places were cut.
pub(super) fn unfuse(s: &mut Session, job: &Job, whole: &Whole, a: &Armature, soft: &[Weights], shapes: &[super::volume::Shape], body: &Anatomy) -> Result<(Zones, usize)> {
    let beast = body.beast;
    let zones: Vec<Zone> = a.bones.keys().map(|b| zone(b)).collect();
    let (mut of, mut lids, mut cuts) = (vec![], vec![], 0);
    // pieces of one colour and shape: a plate of the skirt that touches the hand is still skirt
    let pieces = genga_geo::parts::parts(&whole.mesh, &genga_geo::parts::Parts { most: 120, least: 0.0008, apart: 0.2 }, Some(&whole.color));
    for (k, (n, w)) in job.objects.iter().zip(soft).enumerate() {
        let m = s.doc.mesh_of(n)?.clone();
        let held = faces_of(&m, w, &zones);
        let mut z: Vec<Zone> = held.iter().map(|h| h.first().map_or((0, false), |h| h.0)).collect();
        let t = Topo::new(&m);
        // one patch each: a piece may be several of the same colour, and feet have nothing to do with the belly
        let mut piece = vec![usize::MAX; m.face_count()];
        for (i, p) in pieces.iter().enumerate() {
            p.faces.iter().filter_map(|f| (*f as usize).checked_sub(whole.start[k][1])).for_each(|f| if let Some(x) = piece.get_mut(f) { *x = i });
        }
        let (id, count) = genga_geo::topo::face_islands(&t, |e| { let mut f = t.edge_faces(e); f.next().is_some_and(|a| f.all(|b| piece[a as usize] == piece[b as usize])) });
        let mut patches: Vec<Vec<usize>> = vec![vec![]; count];
        id.iter().enumerate().for_each(|(f, i)| patches[*i as usize].push(f));
        let mut whole_zone: HashMap<Zone, f32> = HashMap::new();
        (0..m.face_count()).for_each(|f| *whole_zone.entry(z[f]).or_default() += m.face_normal_raw(f).length());
        // animals wear no skirts
        for f in patches.iter().filter(|_| !beast) {
            let mut sum: std::collections::BTreeMap<Zone, f32> = Default::default();
            f.iter().for_each(|f| *sum.entry(z[*f]).or_default() += m.face_normal_raw(*f).length());
            // skirt that is taken for hand: most of the patch is something that no hand grows on
            for hand in [(2u8, true), (3u8, true)] {
                // a good part of the arm itself is no skirt
                let Some(size) = sum.get(&hand).filter(|s| **s < 0.35 * whole_zone[&hand]) else { continue };
                // cloth that goes on up the arm is a sleeve
                if sum.get(&(hand.0, false)).is_some_and(|s| *s > 0.1 * size) { continue; }
                let other: Vec<(&Zone, &f32)> = sum.iter().filter(|o| !joined(*o.0, hand, beast)).collect();
                if other.iter().map(|o| o.1).sum::<f32>() > 1.4 * size {
                    let to = *other.into_iter().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
                    f.iter().for_each(|f| if z[*f] == hand { z[*f] = to });
                }
            }
        }
        if !beast { beside(&m, &t, &mut z, &patches, beast); }
        islands(&m, &t, &mut z, &held, beast);
        // whoever weighted a hand knows what belongs together
        let own: Vec<bool> = if s.doc.object(n)?.props.contains_key(JOINTS) { given(&m, a).iter().map(|r| !r.is_empty()).collect() } else { vec![false; m.vert_count()] };
        let bad = |z: &[Zone]| -> Vec<u32> { (0..m.edge_count() as u32).filter(|e| !m.edges[*e as usize].iter().any(|v| own[*v as usize])).filter(|e| { let f: Vec<u32> = t.edge_faces(*e).collect(); let [x, y] = m.edges[*e as usize].map(|v| shapes[k].0[v as usize]); f.iter().any(|a| !body.meet(z[*a as usize], z[f[0] as usize], (x + y) * 0.5)) }).collect() };
        let first = bad(&z);
        if !first.is_empty() {
            refine(&m, &t, &mut z, &first);
            islands(&m, &t, &mut z, &held, beast);
        }
        let edges = creased(&m, &t, &z, bad(&z));
        let key = |p: Vec3| p.to_array().map(f32::to_bits);
        let mut m2 = m.clone();
        if !edges.is_empty() {
            m2 = std::sync::Arc::new(edit::cut_apart(&m, &edges).mesh);
            cuts += genga_geo::topo::chains(&m, &edges).len();
        }
        // the faces have moved in the list: find them again by their middle
        let by: HashMap<[u32; 3], Zone> = (0..m.face_count()).map(|f| (key(m.face_center(f)), z[f])).collect();
        let mut around: Vec<Vec<Zone>> = vec![vec![]; m2.vert_count()];
        let mut closed = vec![];
        for f in 0..m2.face_count() {
            // lids come last; one can lie right on a face of the other part
            match by.get(&key(m2.face_center(f))).filter(|_| f < m.face_count()) {
                Some(z) => m2.face_verts(f).iter().for_each(|v| if !around[*v as usize].contains(z) { around[*v as usize].push(*z) }),
                None => closed.push(f as u32),
            }
        }
        // the middle of a lid belongs to most of what the lid closes
        let mut middle: std::collections::BTreeMap<u32, Vec<(Zone, usize)>> = Default::default();
        for f in &closed {
            let v = m2.face_verts(*f as usize);
            let Some(c) = v.iter().find(|v| around[**v as usize].is_empty()) else { continue };
            let l = middle.entry(*c).or_default();
            for z in v.iter().flat_map(|v| &around[*v as usize]) { match l.iter_mut().find(|c| c.0 == *z) { Some(c) => c.1 += 1, None => l.push((*z, 1)) } }
        }
        for (c, l) in middle { if let Some((z, _)) = l.into_iter().max_by_key(|c| (c.1, c.0)) { around[c as usize].push(z); } }
        if !edges.is_empty() {
            *s.doc.mesh_of_mut(n)? = (*m2).clone();
        }
        of.push(around);
        lids.push(closed);
    }
    Ok((Zones { of, lids }, cuts))
}
/// Without the lines between both legs where the surface is smooth: the front of a robe, which both legs carry. Legs that
/// touch have a crease between them.
fn creased(m: &Mesh, t: &Topo, z: &[Zone], edges: Vec<u32>) -> Vec<u32> {
    let sides = |e: u32| { let mut f = t.edge_faces(e); Some((f.next()? as usize, f.next()? as usize)) };
    let legs = |e: &u32| sides(*e).is_some_and(|(a, b)| matches!((z[a].0, z[b].0), (4, 5) | (5, 4)));
    let (legs, mut out): (Vec<u32>, Vec<u32>) = edges.into_iter().partition(legs);
    for c in genga_geo::topo::chains(m, &legs) {
        let (mut bend, mut long) = (0.0, 1e-20);
        for e in &c.edges {
            let (a, b) = sides(*e).unwrap();
            let (na, nb) = (m.face_normal_raw(a).normalize_or_zero(), m.face_normal_raw(b).normalize_or_zero());
            let l = { let [x, y] = m.edges[*e as usize].map(|v| m.positions[v as usize]); x.distance(y) };
            bend += l * na.angle_between(nb) * (m.face_center(b) - m.face_center(a)).dot(na).signum();
            long += l;
        }
        if bend / long > 0.35 { out.extend(c.edges) }
    }
    out
}
/// Large lids whose corners move apart would stand out like fins when an arm goes up: take them away again. Small ones
/// stay, a hole looks worse.
pub(super) fn drop_lids(s: &mut Session, job: &Job, zones: &Zones, w: &mut [Weights]) -> Result<()> {
    for ((n, lids), w) in job.objects.iter().zip(&zones.lids).zip(w) {
        let m = s.doc.mesh_of(n)?.clone();
        let size = m.bounds().size().max_element();
        let apart = |a: &[(u32, f32)], b: &[(u32, f32)]| 1.0 - a.iter().map(|x| b.iter().find(|y| y.0 == x.0).map_or(0.0, |y| x.1.min(y.1))).sum::<f32>();
        let fins: Vec<u32> = lids.iter().copied().filter(|f| {
            let v = m.face_verts(*f as usize);
            (0..v.len()).any(|i| {
                let (a, b) = (v[i] as usize, v[(i + 1) % v.len()] as usize);
                m.positions[a].distance(m.positions[b]) > 0.08 * size && apart(&w.rows[a], &w.rows[b]) > 0.5
            })
        }).collect();
        if fins.is_empty() { continue; }
        let gone: std::collections::HashSet<u32> = fins.iter().copied().collect();
        let mut used = vec![false; m.vert_count()];
        (0..m.face_count() as u32).filter(|f| !gone.contains(f)).for_each(|f| m.face_verts(f as usize).iter().for_each(|v| used[*v as usize] = true));
        let new = edit::delete(&m, edit::Delete::Faces, &fins).mesh;
        // the vertices that are left keep their order
        if new.vert_count() != used.iter().filter(|u| **u).count() { continue; }
        if w.held.len() == used.len() { let mut u = used.iter(); w.held.retain(|_| *u.next().unwrap()); }
        let mut u = used.iter();
        w.rows.retain(|_| *u.next().unwrap());
        *s.doc.mesh_of_mut(n)? = new;
    }
    Ok(())
}
/// How much each zone holds of a face, the most first, together 1.
fn faces_of(m: &Mesh, w: &Weights, zones: &[Zone]) -> Vec<Vec<(Zone, f32)>> {
    (0..m.face_count()).map(|f| {
        let mut sum: Vec<(Zone, f32)> = vec![];
        for (b, k) in m.face_verts(f).iter().flat_map(|v| &w.rows[*v as usize]) {
            let z = zones[*b as usize];
            match sum.iter_mut().find(|s| s.0 == z) { Some(s) => s.1 += k, None => sum.push((z, *k)) }
        }
        let all: f32 = sum.iter().map(|s| s.1).sum::<f32>().max(1e-20);
        sum.iter_mut().for_each(|s| s.1 /= all);
        sum.sort_by(|a, b| b.1.total_cmp(&a.1));
        sum
    }).collect()
}
/// A small piece belongs to what it hangs together with along most of its border: the plate of a skirt that a hand
/// only touches is skirt, whatever the weights say.
fn beside(m: &Mesh, t: &Topo, z: &mut [Zone], patches: &[Vec<usize>], beast: bool) {
    let total: f32 = (0..m.face_count()).map(|f| m.face_normal_raw(f).length()).sum();
    for _ in 0..3 {
        let mut changed = false;
        for f in patches {
            if f.is_empty() || f.iter().map(|f| m.face_normal_raw(*f).length()).sum::<f32>() > 0.08 * total { continue; }
            let own: std::collections::HashSet<usize> = f.iter().copied().collect();
            let mut count: HashMap<Zone, usize> = HashMap::new();
            f.iter().for_each(|f| *count.entry(z[*f]).or_default() += 1);
            let mine = count.into_iter().max_by_key(|c| (c.1, c.0)).unwrap().0;
            // only hands and forearms lie against other things in the pose that models are made in
            if !mine.1 || !matches!(mine.0, 2 | 3) { continue; }
            let mut border: HashMap<Zone, f32> = HashMap::new();
            for c in f.iter().flat_map(|f| m.face_range(*f)) {
                let [a, b] = m.edges[m.corner_edges[c] as usize];
                for o in t.edge_faces(m.corner_edges[c]).filter(|o| !own.contains(&(*o as usize))) {
                    *border.entry(z[o as usize]).or_default() += m.positions[a as usize].distance(m.positions[b as usize]);
                }
            }
            let (good, bad): (f32, f32) = border.iter().fold((0.0, 0.0), |s, (k, l)| if joined(*k, mine, beast) { (s.0 + l, s.1) } else { (s.0, s.1 + l) });
            if bad > 1.5 * good {
                let most = border.into_iter().filter(|b| !joined(b.0, mine, beast)).max_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0))).unwrap().0;
                f.iter().for_each(|f| z[*f] = most);
                changed = true;
            }
        }
        if !changed { return; }
    }
}
/// A piece of the belt that was taken for a part of the forearm lies in the middle of the belt: it belongs there. But a
/// shoulder plate that an ear touches is not head: what no bone of the head reaches cannot follow it.
fn islands(m: &Mesh, t: &Topo, z: &mut [Zone], held: &[Vec<(Zone, f32)>], beast: bool) {
    let area: Vec<f32> = (0..m.face_count()).map(|f| m.face_normal_raw(f).length()).collect();
    for _ in 0..4 {
        let (id, n) = genga_geo::topo::face_islands(t, |e| { let mut f = t.edge_faces(e); let Some(a) = f.next() else { return false }; f.all(|b| z[a as usize] == z[b as usize]) });
        let mut size = vec![0.0; n];
        let mut of = vec![(0, false); n];
        for f in 0..z.len() { size[id[f] as usize] += area[f]; of[id[f] as usize] = z[f]; }
        let mut most: HashMap<Zone, (f32, usize)> = HashMap::new();
        for i in 0..n { let e = most.entry(of[i]).or_insert((0.0, i)); if size[i] > e.0 { *e = (size[i], i) } }
        let mut border: Vec<HashMap<Zone, f32>> = vec![HashMap::new(); n];
        for (e, [a, b]) in m.edges.iter().enumerate() {
            let f: Vec<u32> = t.edge_faces(e as u32).collect();
            if let [x, y] = f[..] && id[x as usize] != id[y as usize] {
                let l = m.positions[*a as usize].distance(m.positions[*b as usize]);
                *border[id[x as usize] as usize].entry(z[y as usize]).or_default() += l;
                *border[id[y as usize] as usize].entry(z[x as usize]).or_default() += l;
            }
        }
        let mut pull: Vec<HashMap<Zone, f32>> = vec![HashMap::new(); n];
        for f in 0..z.len() { for (k, w) in &held[f] { *pull[id[f] as usize].entry(*k).or_default() += w * area[f] / size[id[f] as usize].max(1e-20); } }
        let mut go: Vec<Option<Zone>> = vec![None; n];
        for i in 0..n {
            if most[&of[i]].1 == i || border[i].is_empty() { continue; }
            let all: f32 = border[i].values().sum();
            let good: f32 = border[i].iter().filter(|(k, _)| joined(**k, of[i], beast)).map(|b| b.1).sum();
            if good < 0.35 * all || size[i] < 0.02 * most[&of[i]].0 {
                go[i] = border[i].iter().filter(|(k, _)| pull[i].get(*k).is_some_and(|p| *p > 0.05)).max_by(|a, b| a.1.total_cmp(b.1).then(a.0.cmp(b.0))).map(|b| *b.0);
            }
        }
        if go.iter().all(Option::is_none) { return; }
        for f in 0..z.len() { if let Some(k) = go[id[f] as usize] { z[f] = k } }
    }
}
/// Move the border between two parts that only touch into the crease between them.
fn refine(m: &Mesh, t: &Topo, z: &mut [Zone], edges: &[u32]) {
    #[derive(PartialEq)]
    struct Next(f32, u32, Zone);
    impl Eq for Next {}
    impl Ord for Next { fn cmp(&self, o: &Self) -> std::cmp::Ordering { o.0.total_cmp(&self.0).then(o.1.cmp(&self.1)) } }
    impl PartialOrd for Next { fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(o)) } }
    let size = m.bounds().size().max_element();
    let center: Vec<Vec3> = (0..m.face_count()).map(|f| m.face_center(f)).collect();
    let normal: Vec<Vec3> = (0..m.face_count()).map(|f| m.face_normal_raw(f).normalize_or_zero()).collect();
    let near = |f: u32| m.face_range(f as usize).flat_map(|c| t.edge_faces(m.corner_edges[c]).collect::<Vec<_>>()).filter(move |o| *o != f).collect::<Vec<u32>>();
    let mut d = vec![f32::INFINITY; m.face_count()];
    let mut heap: BinaryHeap<Next> = edges.iter().flat_map(|e| t.edge_faces(*e).collect::<Vec<_>>()).map(|f| { d[f as usize] = 0.0; Next(0.0, f, z[f as usize]) }).collect();
    let mut band = vec![];
    while let Some(Next(k, f, _)) = heap.pop() {
        if k > d[f as usize] { continue; }
        band.push(f);
        for o in near(f) {
            let l = k + center[f as usize].distance(center[o as usize]);
            if l < 0.035 * size && l < d[o as usize] { d[o as usize] = l; heap.push(Next(l, o, z[o as usize])); }
        }
    }
    let mut done: Vec<bool> = vec![true; m.face_count()];
    band.iter().for_each(|f| done[*f as usize] = false);
    let step = |a: u32, b: u32| {
        let (a, b) = (a as usize, b as usize);
        let hollow = (center[b] - center[a]).dot(normal[a]) > 0.0;
        let bend = if hollow { normal[a].angle_between(normal[b]) } else { 0.0 };
        center[a].distance(center[b]) + 0.12 * size * bend * bend.min(1.0)
    };
    let mut cost = vec![f32::INFINITY; m.face_count()];
    let mut heap: BinaryHeap<Next> = BinaryHeap::new();
    for f in &band { for o in near(*f) { if done[o as usize] { let k = step(o, *f); if k < cost[*f as usize] { cost[*f as usize] = k; heap.push(Next(k, *f, z[o as usize])); } } } }
    while let Some(Next(k, f, w)) = heap.pop() {
        if done[f as usize] { continue; }
        done[f as usize] = true;
        z[f as usize] = w;
        for o in near(f) { if !done[o as usize] { let l = k + step(f, o); if l < cost[o as usize] { cost[o as usize] = l; heap.push(Next(l, o, w)); } } }
    }
}

/// How much of each vertex is held by weights that came with the mesh.
fn given(m: &Mesh, a: &Armature) -> Vec<Vec<(u32, f32)>> {
    let bone: Vec<Option<u32>> = m.vertex_groups.iter().map(|g| a.bones.get_index_of(g).map(|i| i as u32)).collect();
    (0..m.vert_count()).map(|v| m.deform.of(v).iter().filter_map(|w| Some((bone[w.group as usize]?, w.weight))).filter(|w| w.1 > 1e-4).collect()).collect()
}
/// Those weights stay, the found ones fill up what is missing to 1.
pub(super) fn keep_given(m: &Mesh, a: &Armature, w: &mut Weights) {
    for (r, own) in w.rows.iter_mut().zip(given(m, a)) {
        let sum: f32 = own.iter().map(|o| o.1).sum();
        if sum == 0.0 { continue; }
        let rest = (1.0 - sum).max(0.0);
        r.iter_mut().for_each(|x| x.1 *= rest);
        for (b, k) in own { match r.iter_mut().find(|x| x.0 == b) { Some(x) => x.1 += k, None => r.push((b, k)) } }
        r.retain(|x| x.1 > 1e-3);
        r.sort_by(|a, b| b.1.total_cmp(&a.1));
        r.truncate(4);
        let sum: f32 = r.iter().map(|x| x.1).sum();
        r.iter_mut().for_each(|x| x.1 /= sum);
    }
}

/// Cut the triangles where the picture on them changes from steel to something else, so that plates end in a clean line:
/// only where the triangles would make visible teeth, the longest outlines first, and for 6 % more triangles at most.
pub(super) fn outline(s: &mut Session, objects: &[String]) -> Result<()> {
    for n in objects {
        let m = s.doc.mesh_of(n)?.clone();
        let o = s.doc.object(n)?;
        let Some(uv) = m.uv_maps.get(m.active_uv).map(|u| u.data.clone()) else { continue };
        let slots = m.face_material.iter().max().map_or(1, |m| *m as usize + 1);
        let paints: Vec<_> = (0..slots).map(|i| {
            let name = o.materials.get(i).cloned().flatten().or(m.materials.get(i).cloned().flatten()).unwrap_or_default();
            let l = genga_io::paint::level(&s.doc, &name, "Metallic", 1024);
            // its map says that there is no metal at all: then grey is cloth
            let soft = l.mapped() && (0..16384).all(|i| l.at(vec2((i % 128) as f32 + 0.5, (i / 128) as f32 + 0.5) / 128.0) < 0.1);
            (genga_io::paint::paint(&s.doc, &name, 1024), l, soft)
        }).collect();
        if m.face_count() == 0 || paints.iter().all(|p| p.0.picture.is_none()) { continue; }
        let t = Topo::new(&m);
        const N: usize = 17;
        let share: Vec<f32> = (0..m.edge_count() as u32).into_par_iter().map(|e| {
            let mut found: Vec<f32> = vec![];
            for f in t.edge_faces(e) {
                let r = m.face_range(f as usize);
                let Some(c) = r.clone().find(|c| m.corner_edges[*c] == e) else { continue };
                let (a, b) = (uv[c], uv[t.next(c as u32) as usize]);
                let (a, b) = if m.edges[e as usize][0] == m.corner_verts[c] { (a, b) } else { (b, a) };
                let inside = r.clone().map(|c| uv[c]).sum::<Vec2>() / r.len() as f32;
                let (p, l, soft) = &paints[(m.material_of(f as usize) as usize).min(slots - 1)];
                let hard: Vec<bool> = (0..N).map(|i| { let q = a.lerp(b, (i as f32 + 0.5) / N as f32).lerp(inside, 0.02); l.at(q) > 0.5 || !soft && super::stiff::steel(texel(p, q)) }).collect();
                // the place that parts the two best
                let all = hard.iter().filter(|h| **h).count();
                let (mut k, mut best) = (0, usize::MAX);
                let mut before = 0;
                for i in 1..N {
                    before += hard[i - 1] as usize;
                    let wrong = (before + (N - i) - (all - before)).min((i - before) + (all - before));
                    if wrong < best { (k, best) = (i, wrong) }
                }
                if best <= 2 && (2..N - 2).contains(&all) { found.push(k as f32 / N as f32); }
            }
            let k = found.iter().sum::<f32>() / found.len() as f32;
            if (0.1..0.9).contains(&k) { k } else { f32::NAN }
        }).collect();
        let count = share.iter().filter(|k| k.is_finite()).count();
        // speckles all over are no outline
        if count == 0 || count > m.edge_count() / 5 { continue; }
        let size = m.bounds().size().max_element();
        let long: Vec<f32> = m.edges.iter().map(|[a, b]| m.positions[*a as usize].distance(m.positions[*b as usize])).collect();
        let teeth = |e: usize| share[e].is_finite() && long[e] * share[e].min(1.0 - share[e]) > 0.003 * size;
        let inside = |f: usize| m.face_range(f).map(|c| m.corner_edges[c]).filter(|e| teeth(*e as usize)).collect::<Vec<u32>>();
        let line = crate::domains::anim::pieces(m.edge_count(), (0..m.face_count()).flat_map(|f| { let e = inside(f); e.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>() }));
        let mut lines: std::collections::BTreeMap<u32, (f32, Vec<usize>)> = Default::default();
        for e in (0..share.len()).filter(|e| teeth(*e)) { let l = lines.entry(line[e]).or_default(); l.0 += long[e]; l.1.push(e); }
        let mut lines: Vec<(f32, Vec<usize>)> = lines.into_values().collect();
        lines.sort_by(|a, b| b.0.total_cmp(&a.0));
        // a cut edge makes about two more triangles
        let mut left = (0.03 * m.face_count() as f32) as usize;
        let mut cut = vec![f32::NAN; share.len()];
        for (_, l) in lines { if l.len() <= left { left -= l.len(); l.into_iter().for_each(|e| cut[e] = share[e]); } }
        *s.doc.mesh_of_mut(n)? = edit::split_at(&m, &cut);
    }
    Ok(())
}
