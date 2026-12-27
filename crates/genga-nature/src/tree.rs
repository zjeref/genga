//! One finished tree: wood and leaves with three steps of detail each, and the pictures they need.

use crate::{bark::{Skin, bark}, crown::{Card, cards, facing}, far, grow::{Skeleton, grow}, kind::{Fine, Form, Kind, Style, Wish}, leaf, low, paint::{Picture, hex}, strip, wood::{Sway, Wood, wood}};
use genga_core::*;
use rayon::prelude::*;
use std::collections::HashMap;

/// One surface for the graphics card. The three lists share the points.
#[derive(Default, Clone)]
pub struct Part {
    pub points: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    /// sway of the whole tree, phase of the branch, sway of the branch, openness
    pub colors: Vec<[f32; 4]>,
    pub near: Vec<[u32; 3]>,
    pub middle: Vec<[u32; 3]>,
    pub far: Vec<[u32; 3]>,
}
pub struct Pictures {
    /// none when the leaves need no holes (low-poly)
    pub leaves: Option<Picture>,
    pub bark: Picture,
    pub bark_orm: Vec<u8>,
}
pub struct Tree {
    pub kind: String,
    pub height: f32,
    pub wood: Part,
    pub leaves: Part,
    /// the wood of the near step as one closed surface: its points and triangles
    pub closed: (Vec<Vec3>, Vec<[u32; 3]>),
    /// trunk to bump into, or the middle of a bush: radius and height; what one walks through has none
    pub trunk: Option<(f32, f32)>,
    /// what the files of its bark are called: trees with the same bark share them
    pub bark_name: String,
    /// 0 to 1, low on the shady side
    pub moss: f32,
    pub snow: bool,
    /// widths in metres that may vanish before the middle and the far step
    pub steps: [f32; 2],
    /// only trees have one
    pub skeleton: Option<Skeleton>,
}
/// The leaf picture is a grid of 4 x 2 cells: six twigs, and the tree itself from the front and from the side.
const GRID: Vec2 = vec2(4.0, 2.0);
const TWIGS: usize = 6;
/// The lower left corner of a cell and its size, from below like all UVs.
pub fn cell(i: usize) -> (Vec2, Vec2) {
    let (x, y) = if i < TWIGS { (i % 3, i / 3) } else { (3, i - TWIGS) };
    // the upper pictures stand on the upper edge of the lower ones: keep off it, or their feet hang above the card
    (vec2(x as f32, (1 - y) as f32) / GRID, vec2(1.0, if y == 1 { 0.97 } else { 1.0 }) / GRID)
}

/// The same wish always gives the same tree.
pub fn tree(wish: &Wish) -> Result<(Tree, Pictures)> {
    let (k, h) = Kind::for_wish(wish)?;
    let (k, seed, size, name) = (&k, wish.seed, wish.pixels.clamp(64, 2048), wish.kind.as_str());
    if wish.style == Style::LowPoly { return Ok(low::low(k, h, wish)) }
    let sk = grow(k, h, seed, wish.bend);
    let sway = Sway::of(&sk);
    let mut cards = cards(&sk, k, &sway, TWIGS, seed, wish.snow);
    let mut strips = match k.form {
        Form::Crown if k.strands.0 > 0 && !k.bare => strip::hanging(&sk, k, &sway, TWIGS, seed),
        Form::Crown => vec![],
        Form::Whorls => strip::sprays(&sk, k, &sway, TWIGS, seed),
        Form::Palm => strip::palm(&sk, k, TWIGS, seed),
    };
    // snow lies on the long leaves too
    if wish.snow { for s in &mut strips { s.cell = s.cell % (TWIGS / 2) + TWIGS / 2 } }

    if k.soft {
        // a bush has no wood to save on: it gives up leaves, a few everywhere
        let (n, room) = (cards.len(), 600usize.saturating_sub(wood(&sk, &k.near_wood, k, seed, 0).triangles.len()) / 4);
        let mut i = 0;
        if n > room { cards.retain(|_| { i += 1; (i - 1) * room / n != i * room / n }) }
    }
    let mut l = Part::default();
    l.near = add_cards(&mut l, &sk, cards.iter(), 1.0, true);
    let more = strip::add(&mut l, strips.iter(), true, 1.0);
    l.near.extend(more);
    l.middle = add_cards(&mut l, &sk, cards.iter().filter(|c| c.keep), (1.0 / k.middle).sqrt() * 0.98, false);
    let more = strip::add(&mut l, strips.iter().filter(|s| s.keep), false, if k.form == Form::Palm { 1.15 } else { 1.0 / k.middle.max(0.45) });
    l.middle.extend(more);

    // the leaves come first, the wood gets the triangles that are left
    let most = if k.soft { [600, 260] } else { [7000, 2000] };
    let ((twigs, skin), (near, middle)) = rayon::join(
        || rayon::join(|| (0..TWIGS).into_par_iter().map(|i| leaf::twig(&k.leaf, size, 1 + i as u64, k.bare, wish.snow && i >= TWIGS / 2)).collect::<Vec<Picture>>(), || bark(&k.bark, size * 2, 5)),
        || rayon::join(|| within(&sk, &k.near_wood, k, seed, most[0] - l.near.len().min(most[0])), || within(&sk, &k.middle_wood, k, seed, most[1] - l.middle.len().min(most[1]))),
    );
    let Skin { picture: bark, orm } = skin;
    let mut w = Part::default();
    w.near = add_wood(&mut w, &near);
    w.middle = add_wood(&mut w, &middle);
    // Godot wants something in every step: one small triangle inside the trunk
    w.far = vec![w.middle[0]];

    let mean = bark.color.iter().map(|c| c.truncate()).sum::<Vec3>() / bark.color.len() as f32;
    let atlas = close(&w, &mut l, &twigs, mean, hex(&k.leaf.top), size);
    let trunk = &sk.limbs[0];
    let free = (k.clear * h).max(1.6).min(h);
    let tree = Tree { kind: name.into(), height: h, trunk: if k.soft { wish.collision.then_some((k.wide * h * 0.55, h * 0.8)) } else { Some((trunk.radius(0.05 * h + free * 0.4) * 1.15, free)) }, bark_name: bark_name(wish), moss: (k.bark.moss * 6.0).min(1.0), snow: wish.snow, steps: steps(h), wood: w, leaves: l, closed: (near.points, near.triangles), skeleton: Some(sk) };
    Ok((tree, Pictures { leaves: Some(atlas), bark, bark_orm: orm }))
}
/// The wood with at most `room` triangles: it gets coarser along the limbs first, then around them, and at last it leaves out twigs.
pub fn within(sk: &Skeleton, fine: &Fine, k: &Kind, seed: u64, room: usize) -> Wood {
    let mut f = *fine;
    let mut w = wood(sk, &f, k, seed, 0);
    for step in 0..15 {
        if w.triangles.len() <= room { break }
        if step < 12 {
            let (what, least) = match step % 4 { 0 => (&mut f.pieces[1], 2), 1 => (&mut f.pieces[2], 1), 2 => (&mut f.pieces[0], 3), _ => (&mut f.sides[1], 4) };
            if *what <= least { continue }
            *what -= 1;
        }
        w = wood(sk, &f, k, seed, (step + 1usize).saturating_sub(12));
    }
    w
}
fn add_wood(p: &mut Part, w: &Wood) -> Vec<[u32; 3]> {
    let mut normals = vec![Vec3::ZERO; w.points.len()];
    for t in &w.triangles {
        let [a, b, c] = t.map(|i| w.points[i as usize]);
        let n = (b - a).cross(c - a).normalize_or_zero();
        for (i, (x, y, z)) in t.iter().zip([(a, b, c), (b, c, a), (c, a, b)]) { normals[*i as usize] += n * (y - x).angle_between(z - x).max(0.0) }
    }
    let mut known: HashMap<(u32, [i32; 2]), u32> = HashMap::new();
    w.triangles.iter().zip(&w.uvs).map(|(t, uv)| {
        let mut out = [0; 3];
        for j in 0..3 {
            let key = (t[j], [(uv[j].x * 4096.0).round() as i32, (uv[j].y * 4096.0).round() as i32]);
            out[j] = *known.entry(key).or_insert_with(|| {
                p.points.push(w.points[t[j] as usize]);
                p.normals.push(normals[t[j] as usize].normalize_or(Vec3::Z));
                p.uvs.push(uv[j]);
                p.colors.push(w.colors[t[j] as usize]);
                p.points.len() as u32 - 1
            });
        }
        out
    }).collect()
}
/// Cards of four triangles around a raised middle, or flat ones of two.
fn add_cards<'a>(p: &mut Part, sk: &Skeleton, cards: impl Iterator<Item = &'a Card>, scale: f32, cup: bool) -> Vec<[u32; 3]> {
    let mut out = vec![];
    for c in cards {
        let base = p.points.len() as u32;
        let at = cell(c.cell);
        let mut put = |x: f32, y: f32, z: f32| {
            let q = c.at + (c.x * x + c.y * y) * scale + c.cup * z;
            p.points.push(q);
            p.normals.push(facing(sk, c.clump, q));
            p.uvs.push(at.0 + (vec2(x, y) * 0.5 + 0.5) * at.1);
            // the end of the twig gives more than its foot
            p.colors.push([c.sway[0], c.sway[1], (c.sway[2] + 0.12 * (y + 1.0)).min(1.0), c.open]);
        };
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] { put(x, y, 0.0) }
        if cup {
            put(0.0, 0.0, 1.0);
            for i in 0..4 { out.push([base + i, base + (i + 1) % 4, base + 4]) }
        } else {
            out.extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
        }
    }
    out
}
/// Bark differs with the kind and with three ages; the style has its own.
pub fn bark_name(w: &Wish) -> String {
    let age = if w.age < 0.25 { "_young" } else if w.age > 0.75 { "_old" } else { "" };
    let more = if w.style == Style::LowPoly { match w.season { crate::kind::Season::Summer => "_paint", crate::kind::Season::Spring => "_paint_spring", crate::kind::Season::Autumn => "_paint_autumn", crate::kind::Season::Winter => "_paint_winter" } } else { "_bark" };
    format!("{}{age}{more}", w.kind)
}
/// Large things keep their detail for longer.
pub fn steps(h: f32) -> [f32; 2] {
    let k = (h / 9.0).clamp(0.12, 1.4).powf(0.75);
    [crate::godot::STEPS[0] * k, crate::godot::STEPS[1] * k]
}
/// Puts the pictures together and adds the last step: the finished plant itself, seen from the front and from the side, on two cards.
pub fn close(w: &Part, l: &mut Part, twigs: &[Picture], mean: Vec3, leaf: Vec3, size: usize) -> Picture {
    let mut atlas = Picture::new(size * GRID.x as usize, size * GRID.y as usize);
    for (i, t) in twigs.iter().enumerate() { atlas.paste(t, i % 3 * size, i / 3 * size) }
    // ---- two pictures of the whole tree on crossed cards
    let wide = w.points.iter().chain(&l.points).map(|p| p.x.abs().max(p.y.abs())).fold(0.0, f32::max).max(w.points.iter().chain(&l.points).map(|p| p.z).fold(0.0, f32::max) / 2.0) * 2.04;
    let foot = vec3(0.0, 0.0, -0.01 * wide);
    let views: Vec<Picture> = [Vec3::Y, Vec3::NEG_X].into_par_iter().map(|into| far::view(&[(w, None, mean), (&*l, Some(&atlas), leaf)], into, foot, wide, size)).collect();
    for (i, v) in views.iter().enumerate() { atlas.paste(v, 3 * size, i * size) }
    atlas.bleed(24);
    // the card ends where the tree ends
    let tall = (w.points.iter().chain(&l.points).map(|p| p.z).fold(0.0, f32::max) / wide + 0.03).min(1.0);
    for (i, into) in [Vec3::Y, Vec3::NEG_X].into_iter().enumerate() {
        let right = into.cross(Vec3::Z).normalize();
        let base = l.points.len() as u32;
        let corner = cell(TWIGS + i);
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, tall), (0.0, tall)] {
            l.points.push(foot + right * (x - 0.5) * wide + Vec3::Z * y * wide);
            l.normals.push(-into);
            l.uvs.push(corner.0 + vec2(x, y) * corner.1);
            l.colors.push([0.8 * y * y, 0.0, 0.0, 1.0]);
        }
        l.far.extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
    }
    atlas
}
