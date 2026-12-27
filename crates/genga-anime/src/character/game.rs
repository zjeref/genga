//! The light figure for games: two meshes, one material with one picture, only the bones of a human
//! skeleton and a few that swing, at most four of them per vertex.

use super::{body::*, build::Piece, geo::*, looks::*, outfit::Shelf, paint, rig::Rig, spec::*};
use genga_core::*;
use rayon::prelude::*;
use std::collections::HashMap;

/// The faces a light figure can make: those that every player of characters knows.
pub const EXPRESSIONS: [&str; 18] = ["neutral", "happy", "angry", "sad", "relaxed", "surprised", "aa", "ih", "ou", "ee", "oh", "blink", "blinkLeft", "blinkRight", "lookUp", "lookDown", "lookLeft", "lookRight"];
/// Pixels along the picture's side, the small one first.
const SIZES: [usize; 2] = [1024, 2048];

/// Take away the skin under the hair, still in head coordinates.
pub fn bare(s: &mut Shape, p: &Person, skin: u16) {
    if matches!(p.hair.style, HairStyle::Bald | HairStyle::Buzz | HairStyle::Undercut | HairStyle::ShavedSides | HairStyle::Mohawk) {
        return;
    }
    let under = |v: Vec3| v.z > 0.86 || (v.y > 0.06 && v.z > 0.60) || (v.y > 0.22 && v.z > 0.36);
    s.faces.retain(|f| f.mat != skin || !f.v.iter().all(|i| under(s.verts[*i as usize].p)));
}

/// Bones lie as in Godot's human skeleton, here with the arms down by `SLOPE`.
pub fn godot(a: &mut Armature, body: &Body) {
    let roles = a.humanoid.clone();
    for h in GODOT_HUMAN {
        let Some(b) = roles.get(h.role).and_then(|n| a.bones.get_mut(n)) else { continue };
        let arm = ["Arm", "Hand", "Thumb", "Index", "Middle", "Ring", "Little"].iter().any(|n| h.role.contains(n));
        let turn = if !arm { Quat::IDENTITY } else if h.role.starts_with("left") { body.arm_turn } else { body.arm_turn.inverse() };
        b.roll = b.roll_for_z(turn * Vec3::from(h.z));
    }
}
/// The bone below all others, for movement over the ground.
fn root(a: &mut Armature) {
    let mut b = Bone { tail: Vec3::Z * 0.1, ..Default::default() };
    b.roll = b.roll_for_z(Vec3::NEG_Y);
    a.bones.shift_insert(0, "Root".into(), b);
    a.bones["Hips"].parent = Some("Root".into());
}
/// Which bones do the work of every bone: itself, or for a helper the real ones it stands between.
fn helpers(rig: &mut Rig) -> Vec<Vec<(u16, f32)>> {
    let at: HashMap<String, u16> = rig.names.iter().enumerate().map(|(i, n)| (n.clone(), i as u16)).collect();
    let mut all: Vec<Vec<(u16, f32)>> = vec![];
    let mut gone = vec![];
    for (i, n) in rig.names.iter().enumerate() {
        let own = vec![(i as u16, 1.0f32)];
        let parent = rig.arm.bones[n].parent.clone();
        if n.ends_with("ElbowTwist") {
            all.push(vec![(at[&n.replace("ElbowTwist", "LowerArm")], 1.0)]);
            gone.push(n.clone());
            continue;
        }
        if rig.follow.iter().any(|f| f.0 == *n) {
            // turns with others by a share: the same share of the weight goes to them
            let mut mix = vec![(at[&parent.expect("a helper has a parent")], 1.0)];
            for (_, from, share, twist) in rig.follow.iter().filter(|f| f.0 == *n) {
                if !twist {
                    mix.iter_mut().for_each(|m| m.1 *= 1.0 - share);
                    mix.push((at[from], *share));
                }
            }
            all.push(mix);
            gone.push(n.clone());
            continue;
        }
        let Some(p) = parent.and_then(|p| at.get(&p).copied()).filter(|p| (*p as usize) < i && all[*p as usize][..] != [(*p, 1.0)]) else {
            all.push(own);
            continue;
        };
        let mix = &all[p as usize];
        // a chain below a helper hangs on the bone that rules there; if none does, on the hips, and the
        // others keep a share, so that it goes along without swinging too
        if gone.contains(&rig.names[p as usize]) {
            let top = mix.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            let (to, share) = if top.1 < 0.6 { (b::HIPS, 0.15) } else { (top.0, 1.0) };
            let others: f32 = mix.iter().filter(|m| m.0 != to).map(|m| m.1).sum();
            rig.arm.bones[n].parent = Some(rig.names[to as usize].clone());
            rig.arm.bones[n].use_connect = false;
            all.push(std::iter::once((i as u16, share)).chain(mix.iter().filter(|m| m.0 != to && share < 1.0).map(|m| (m.0, m.1 * (1.0 - share) / others.max(1e-6)))).collect());
        } else {
            all.push(mix.iter().map(|m| if m.0 == p { (i as u16, m.1) } else { *m }).collect());
        }
    }
    for n in &gone {
        rig.arm.bones.shift_remove(n);
    }
    root(&mut rig.arm);
    rig.follow.clear();
    all
}
fn onto(s: Skin, real: &[Vec<(u16, f32)>]) -> Skin {
    let mut all: Vec<(u16, f32)> = vec![];
    for (b, w) in s.0.iter().filter(|w| w.1 > 0.0) {
        for (to, share) in &real[*b as usize] {
            match all.iter_mut().find(|a| a.0 == *to) {
                Some(a) => a.1 += w * share,
                None => all.push((*to, w * share)),
            }
        }
    }
    all.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    all.truncate(4);
    // what is hardly there only costs time in a game
    let most = all.first().map_or(1.0, |a| a.1);
    all.retain(|a| a.1 > 0.02 * most);
    let sum: f32 = all.iter().map(|a| a.1).sum();
    let mut s = Skin::default();
    s.0.iter_mut().zip(all).for_each(|(d, (b, w))| *d = (b, w / sum));
    s
}

/// What lies close under another layer: out of sight, and in the way as soon as faces get larger.
/// It goes, but for a border; that sinks in a little. What lies on something comes out a little.
fn covered(s: &mut Shape, names: &[String], hair: &[bool], by: f32) {
    let tree = genga_geo::bvh::MeshBvh::new(&s.build(names).0);
    let n = s.normals();
    let mut own = vec![u16::MAX; s.verts.len()];
    s.faces.iter().for_each(|f| f.v.iter().for_each(|v| own[*v as usize] = f.mat));
    let faces = &s.faces;
    // Some(same way out) = there is another layer above
    let over: Vec<Option<bool>> = s.verts.par_iter().enumerate().map(|(i, v)| {
        let hit = tree.ray(v.p + n[i] * 1e-4, n[i], 0.022)?;
        let m = faces[hit.face as usize].mat;
        (m != own[i] && !hair[m as usize] && !hair[own[i] as usize]).then(|| hit.normal.dot(n[i]) > 0.0)
    }).collect();
    let mut deep: Vec<bool> = over.iter().map(|o| o.is_some()).collect();
    for f in &s.faces {
        if f.v.iter().any(|v| over[*v as usize].is_none()) {
            f.v.iter().for_each(|v| deep[*v as usize] = false);
        }
    }
    // a stripe, a pocket: a thing that lies on another with nearly all of itself
    let lies: Vec<bool> = s.verts.par_iter().enumerate().map(|(i, v)| {
        let other = |m: u16| m != own[i] && !hair[m as usize] && !hair[own[i] as usize];
        over[i].is_none() && own[i] != u16::MAX && tree.ray(v.p - n[i] * 1e-4, -n[i], by * 0.8).is_some_and(|h| other(faces[h.face as usize].mat) && h.normal.dot(n[i]) > 0.5)
    }).collect();
    let mut trim = vec![[0usize; 2]; hair.len()];
    lies.iter().zip(&own).filter(|x| *x.1 != u16::MAX).for_each(|(l, m)| trim[*m as usize][*l as usize] += 1);
    s.faces.retain(|f| !f.v.iter().all(|v| deep[*v as usize]));
    for (i, v) in s.verts.iter_mut().enumerate() {
        if deep[i] && over[i] == Some(true) {
            v.p -= n[i] * by;
        } else if own[i] != u16::MAX && trim[own[i] as usize][1] > trim[own[i] as usize][0] * 3 {
            v.p += n[i] * by * 0.4;
        }
    }
    s.tidy();
}

/// The finished meshes: body with hair and clothes, and the face with its expressions.
/// `keys`: where the vertices of the face are in each expression.
pub fn pieces(budget: usize, [mut body, mut face]: [Shape; 2], keys: &[(&str, Vec<Vec3>)], shelf: &mut Shelf, rig: &mut Rig, p: &Person) -> Vec<Piece> {
    // glass cannot be in a picture without alpha
    let clear = |m: u16| { let f = &shelf.looks[m as usize].1; f.clear || f.alpha < 0.5 };
    body.faces.retain(|f| !clear(f.mat));
    body.tidy();
    let hair: Vec<bool> = shelf.looks.iter().map(|l| l.0.contains("Hair") && l.0 != "Hair Tie").collect();
    covered(&mut body, &rig.names, &hair, 0.0025 * p.height);
    let real = helpers(rig);
    for v in body.verts.iter_mut().chain(&mut face.verts) {
        v.skin = onto(v.skin, &real);
    }
    // the vertices carry what a material can say only once: line width, shadows of other things
    for s in [&mut body, &mut face] {
        for f in &s.faces {
            let l = &shelf.looks[f.mat as usize].1;
            f.v.iter().for_each(|v| s.verts[*v as usize].look[1] = l.line);
            f.v.iter().for_each(|v| s.verts[*v as usize].look[2] = if l.glow { 0.0 } else { l.shadow });
        }
        s.verts.iter_mut().for_each(|v| (v.look[0], v.look[1]) = (v.look[0] * v.look[1], 0.0));
    }
    let names = &rig.names;
    let made = |s: &Shape, keys: &[(&str, Vec<Vec3>)]| {
        let (mut m, slots) = s.build(names);
        if !keys.is_empty() {
            m.shape_keys = std::iter::once(ShapeKey { name: "Basis".into(), positions: m.positions.clone() }).chain(keys.iter().map(|(n, p)| ShapeKey { name: (*n).into(), positions: p.clone().into() })).collect();
        }
        (m, slots)
    };
    let count = |s: &Shape| s.faces.iter().map(|f| if f.v[2] == f.v[3] { 1 } else { 2 }).sum::<usize>();
    let (nb, nf) = (count(&body), count(&face));
    // the face is what one looks at: a third of a small budget, all it has of a large one
    let share = (lerp(0.36, 0.27, smoothstep(5000.0, 15000.0, budget as f32)) * budget as f32) as usize;
    let to_face = share.max(budget.saturating_sub(nb)).min(nf);
    let to_body = budget - to_face;
    let hands = |b: u16| (b::HAND..b::HAND + 2).contains(&b) || (b::THUMB..b::ELBOW).contains(&b);
    let matters = |s: &Shape| -> Vec<f32> {
        let mut locks = vec![false; s.verts.len()];
        s.faces.iter().filter(|f| hair[f.mat as usize]).for_each(|f| f.v.iter().for_each(|v| locks[*v as usize] = true));
        s.verts.iter().zip(locks).map(|(v, lock)| {
            let top = v.skin.0.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            // fingers are thin, joints have to bend, a skirt lies over the lap of who sits
            if hands(top.0) { 6.0 } else if names[top.0 as usize].starts_with("Skirt") { 3.5 } else if lock { if v.p.y < -0.02 * p.height { 4.0 } else { 0.7 } } else { 1.0 + 2.0 * (1.0 - top.1) }
        }).collect()
    };
    let mut out: Vec<Piece> = [("Body", &body, to_body, nb, &[][..]), ("Face", &face, to_face, nf, keys)]
        .into_par_iter()
        .map(|(name, s, goal, now, keys)| {
            let (m, slots) = made(s, keys);
            let mesh = genga_geo::decimate::collapse_by(&m, goal as f32 / now.max(1) as f32, &if keys.is_empty() { matters(s) } else { vec![] });
            Piece { name: name.into(), mesh: settle(mesh), slots }
        })
        .collect();
    atlas(&mut out, shelf, p);
    out
}

/// What fewer faces bring along: one normal per vertex again wherever its faces nearly agree, and
/// again not more than four bones per vertex.
fn settle(mut m: Mesh) -> Mesh {
    let mut sum = vec![Vec3::ZERO; m.vert_count()];
    m.corner_verts.iter().zip(m.corner_normals.iter()).for_each(|(v, n)| sum[*v as usize] += *n);
    // within one cloth nearly everything is smooth, or slivers would show as strokes; an edge stays between two
    let mut mats = vec![(u16::MAX, 0u16); m.vert_count()];
    for f in 0..m.face_count() {
        let k = m.material_of(f) as u16;
        m.face_range(f).for_each(|c| { let x = &mut mats[m.corner_verts[c] as usize]; *x = (x.0.min(k), x.1.max(k)) });
    }
    m.corner_normals = m.corner_verts.iter().zip(m.corner_normals.iter()).map(|(v, n)| {
        let (s, (lo, hi)) = (sum[*v as usize].normalize_or(*n), mats[*v as usize]);
        if s.dot(*n) > if lo == hi { 0.15 } else { 0.7 } { s } else { *n }
    }).collect();
    let (mut offsets, mut weights) = (vec![0], vec![]);
    for w in m.deform.offsets.windows(2) {
        let mut own: Vec<VertWeight> = m.deform.weights[w[0] as usize..w[1] as usize].to_vec();
        own.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        let most = own.first().map_or(0.0, |w| w.weight);
        own.truncate(4);
        own.retain(|w| w.weight > 0.02 * most);
        let sum: f32 = own.iter().map(|w| w.weight).sum();
        weights.extend(own.iter().map(|w| VertWeight { weight: w.weight / sum, ..*w }));
        offsets.push(weights.len() as u32);
    }
    m.deform = Deform { offsets: offsets.into(), weights: weights.into() };
    m
}
/// A place in the picture: pixels, and the part of the material's own UVs that is there.
struct Tile {
    look: usize,
    from: Vec2,
    size: Vec2,
    px: [usize; 2],
    at: [usize; 2],
}
const PAD: usize = 6;

/// All materials become one with a common picture, and one for the shadows.
fn atlas(pieces: &mut [Piece], shelf: &mut Shelf, p: &Person) {
    // which part of every material's picture is in use
    let mut seen: IndexMap<usize, (Vec2, Vec2)> = IndexMap::new();
    for p in pieces.iter() {
        for f in 0..p.mesh.face_count() {
            let look = p.slots[p.mesh.material_of(f) as usize] as usize;
            let b = seen.entry(look).or_insert((Vec2::INFINITY, Vec2::NEG_INFINITY));
            for c in p.mesh.face_range(f as u32 as usize) {
                let uv = p.mesh.uv_maps[0].data[c];
                *b = (b.0.min(uv), b.1.max(uv));
            }
        }
    }
    seen.sort_unstable_keys();
    let pics: HashMap<&str, image::RgbaImage> = shelf.images.par_iter().filter_map(|(n, i)| Some((&**n, image::load_from_memory(&i.packed).ok()?.into_rgba8()))).collect();
    let pic = |look: usize| match &shelf.looks[look].1.paint { Paint::Picture(n, _) => pics.get(&**n), Paint::Flat(_) => None };
    let mut tiles: Vec<Tile> = seen.iter().map(|(look, (a, b))| Tile { look: *look, from: *a, size: (*b - *a).max(Vec2::splat(1e-4)), px: [0; 2], at: [0; 2] }).collect();
    let mut side = SIZES[1];
    'fit: for s in SIZES {
        side = s;
        for shrink in 0..if s == SIZES[1] { 60 } else { 1 } {
            let k = 0.93f32.powi(shrink);
            for t in &mut tiles {
                t.px = match pic(t.look) {
                    Some(i) => [(t.size.x * i.width() as f32 * k).round() as usize, (t.size.y * i.height() as f32 * k).round() as usize].map(|n| n.clamp(8, side - 2 * PAD)),
                    None => [16; 2],
                };
            }
            if pack(&mut tiles, side) {
                break 'fit;
            }
        }
    }
    let mut px = [vec![0u8; side * side * 4], vec![0u8; side * side * 4]];
    let byte = |c: Vec3| (c.clamp(Vec3::ZERO, Vec3::ONE) * 255.0 + 0.5).to_array().map(|v| v as u8);
    for t in &tiles {
        let f = &shelf.looks[t.look].1;
        let dark = |c: Rgb| if f.glow { c } else { std::array::from_fn(|i| c[i] * f.shade[i]) };
        let image = pic(t.look);
        for y in 0..t.px[1] + 2 * PAD {
            for x in 0..t.px[0] + 2 * PAD {
                let c = match (&f.paint, image) {
                    (Paint::Picture(_, tint), Some(i)) => {
                        let u = t.from + t.size * vec2((x as f32 - PAD as f32 + 0.5) / t.px[0] as f32, 1.0 - (y as f32 - PAD as f32 + 0.5) / t.px[1] as f32);
                        let c = sample(i, u);
                        std::array::from_fn(|k| c[k] * tint[k])
                    }
                    (Paint::Picture(_, c) | Paint::Flat(c), _) => *c,
                };
                let to = ((t.at[1] + y) * side + t.at[0] + x) * 4;
                for (px, c) in px.iter_mut().zip([c, dark(c)]) {
                    let [r, g, b] = byte(paint::screen(c));
                    px[to..to + 4].copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
    }
    let place: HashMap<usize, (Vec2, Vec2, Vec2, Vec2)> = tiles.iter().map(|t| {
        let [w, h] = t.px.map(|n| n as f32 / side as f32);
        let at = vec2((t.at[0] + PAD) as f32 / side as f32, 1.0 - (t.at[1] + PAD) as f32 / side as f32 - h);
        // one colour: the middle of its patch
        if pic(t.look).is_none() { (t.look, (t.from, Vec2::ONE, at + vec2(w, h) * 0.5, Vec2::ZERO)) } else { (t.look, (t.from, t.size, at, vec2(w, h))) }
    }).collect();
    for p in pieces.iter_mut() {
        let mut uv = p.mesh.uv_maps[0].data.to_vec();
        for f in 0..p.mesh.face_count() {
            let (from, size, at, by) = place[&(p.slots[p.mesh.material_of(f) as usize] as usize)];
            for c in p.mesh.face_range(f) {
                uv[c] = at + (uv[c] - from) / size * by;
            }
        }
        p.mesh.uv_maps[0].data = uv.into();
        p.mesh.face_material = Default::default();
        p.slots = vec![0];
    }
    let [color, shade] = px.map(|px| paint::pack(&px, side, side));
    *shelf = Shelf { looks: vec![], images: vec![("Color".into(), color), ("Shade".into(), shade)] };
    shelf.add("Material", Finish { line_color: ink(p.hair.color), atlas: Some("Shade".into()), ..Finish::picture("Color", [1.0; 3], [1.0; 3]) });
}
/// Bilinear, repeats beyond its borders, linear light.
fn sample(i: &image::RgbaImage, uv: Vec2) -> Rgb {
    let (w, h) = (i.width() as i64, i.height() as i64);
    let (x, y) = (uv.x * w as f32 - 0.5, (1.0 - uv.y) * h as f32 - 0.5);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let at = |dx: i64, dy: i64| { let p = i.get_pixel((x.floor() as i64 + dx).rem_euclid(w) as u32, (y.floor() as i64 + dy).rem_euclid(h) as u32); vec3(p[0] as f32, p[1] as f32, p[2] as f32) / 255.0 };
    paint::linear(at(0, 0).lerp(at(1, 0), fx).lerp(at(0, 1).lerp(at(1, 1), fx), fy))
}
/// Put the tiles in rows, high ones first.
fn pack(tiles: &mut [Tile], side: usize) -> bool {
    let mut order: Vec<usize> = (0..tiles.len()).collect();
    order.sort_by_key(|i| (std::cmp::Reverse(tiles[*i].px[1]), *i));
    let (mut x, mut y, mut high) = (0, 0, 0);
    for i in order {
        let [w, h] = tiles[i].px.map(|n| n + 2 * PAD);
        if x + w > side {
            (x, y, high) = (0, y + high, 0);
        }
        if y + h > side {
            return false;
        }
        tiles[i].at = [x, y];
        x += w;
        high = high.max(h);
    }
    true
}
