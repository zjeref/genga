use crate::{far, kind::{Kind, Style, Wish, kinds}, tree::{Part, Tree, tree}, plant, plants};
use genga_core::Vec3;
use std::collections::HashMap;

fn wish(kind: &str, seed: u64) -> Wish {
    Wish { kind: kind.into(), seed, pixels: 64, ..Default::default() }
}
/// Edges that do not have exactly one neighbour running the other way.
fn open_edges(t: &[[u32; 3]]) -> usize {
    let mut n: HashMap<(u32, u32), i32> = HashMap::new();
    for t in t { for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] { *n.entry((a, b)).or_default() += 1 } }
    n.iter().filter(|((a, b), c)| **c != 1 || n.get(&(*b, *a)) != Some(&1)).count()
}
fn volume(p: &[Vec3], t: &[[u32; 3]]) -> f32 {
    t.iter().map(|t| { let [a, b, c] = t.map(|i| p[i as usize]); a.dot(b.cross(c)) / 6.0 }).sum()
}
fn count(t: &Tree) -> [usize; 3] {
    [t.wood.near.len() + t.leaves.near.len(), t.wood.middle.len() + t.leaves.middle.len(), t.wood.far.len() + t.leaves.far.len()]
}
/// The outline of one step from the front, as pixels.
fn outline(t: &Tree, leaves: Option<&crate::Picture>, pick: fn(&Part) -> &Vec<[u32; 3]>, wide: f32) -> Vec<bool> {
    let only = |p: &Part| Part { near: pick(p).clone(), ..p.clone() };
    let (w, l) = (only(&t.wood), only(&t.leaves));
    far::view(&[(&w, None, Vec3::ONE), (&l, leaves, Vec3::ONE)], Vec3::Y, Vec3::ZERO, wide, 64).color.iter().map(|c| c.w > 0.3).collect()
}
fn same(a: &[bool], b: &[bool]) -> f32 {
    let both = a.iter().zip(b).filter(|(a, b)| **a && **b).count();
    let any = a.iter().zip(b).filter(|(a, b)| **a || **b).count();
    both as f32 / any.max(1) as f32
}

#[test]
fn trees_are_closed_and_light() {
    for k in kinds() {
        for (seed, style, age) in [(1, Style::Natural, 0.5), (2, Style::Natural, 0.0), (3, Style::Natural, 1.0), (11, Style::Natural, 0.8), (2, Style::Natural, 0.5), (7, Style::Natural, 0.6), (4, Style::LowPoly, 0.5)] {
            let (t, _) = tree(&Wish { style, age, ..wish(k, seed) }).unwrap();
            assert_eq!(open_edges(&t.closed.1), 0, "{k} {seed} is open");
            assert!(volume(&t.closed.0, &t.closed.1) > 0.0, "{k} {seed} is inside out");
            let [near, middle, far] = count(&t);
            let most = if style == Style::LowPoly { [1500, 500] } else if k == "bush" { [600, 260] } else { [7000, 2000] };
            assert!(near <= most[0] && middle <= most[1] && middle < near && far < 20, "{k} {seed} {style:?}: {near} / {middle} / {far}");
        }
    }
}
#[test]
fn the_foot_stands_still() {
    for k in kinds() {
        let (t, _) = tree(&wish(k, 5)).unwrap();
        for (p, c) in t.wood.points.iter().zip(&t.wood.colors) {
            if p.z <= 0.0 { assert!(c[0] == 0.0 && c[2] == 0.0, "{k}: the foot moves") }
            assert!(c.iter().all(|v| (0.0..=1.0).contains(v)), "{k}: {c:?}");
        }
        let most = t.leaves.colors.iter().map(|c| c[0].max(c[2])).fold(0.0, f32::max);
        assert!(most > 0.6 || t.leaves.near.is_empty(), "{k}: nothing moves");
    }
}
#[test]
fn the_steps_have_one_outline() {
    for k in kinds() {
        let (t, p) = tree(&wish(k, 6)).unwrap();
        let wide = t.height * 1.6;
        let near = outline(&t, p.leaves.as_ref(), |p| &p.near, wide);
        let middle = outline(&t, p.leaves.as_ref(), |p| &p.middle, wide);
        let far = outline(&t, p.leaves.as_ref(), |p| &p.far, wide);
        let (m, f) = (same(&near, &middle), same(&near, &far));
        // a crown of twigs without leaves is thin lines: there only the place counts
        assert!(k == "dead" || m > 0.55, "{k}: the middle step covers another outline ({m:.2})");
        assert!(k == "dead" || f > 0.75, "{k}: the far step covers another outline ({f:.2})");
    }
}
#[test]
fn ground_repeats() {
    for k in crate::grounds() {
        let n = 128;
        let g = crate::ground(k, 3, n, None).unwrap();
        let c = |x: usize, y: usize| g.picture.color[y * n + x].truncate();
        // the step over the edge is as large as any other step
        let (mut over, mut inside) = (0.0, 0.0);
        for i in 0..n {
            over += c(n - 1, i).distance(c(0, i)) + c(i, n - 1).distance(c(i, 0));
            inside += [16, 47, 80, 111].iter().map(|x| c(*x, i).distance(c(x + 1, i)) + c(i, *x).distance(c(i, x + 1))).sum::<f32>() / 4.0;
        }
        assert!(over < inside * 1.6 + 0.4, "{k} has a seam: {over} at its edge, {inside} inside");
        assert_eq!(crate::ground(k, 3, n, None).unwrap().orm, g.orm);
    }
    assert!(crate::ground("lava", 1, 64, None).is_err());
}
#[test]
fn a_seed_is_a_tree() {
    let (a, pa) = tree(&wish("oak", 7)).unwrap();
    let (b, pb) = tree(&wish("oak", 7)).unwrap();
    let (c, _) = tree(&wish("oak", 8)).unwrap();
    assert_eq!(a.closed, b.closed);
    assert_eq!(a.leaves.points, b.leaves.points);
    assert_eq!(pa.leaves.unwrap().color_png(), pb.leaves.unwrap().color_png());
    assert_ne!(a.closed.0, c.closed.0);
}
#[test]
fn leaves_hang_on_wood() {
    // no card further from a twig than its own length
    for k in ["oak", "birch", "pine", "sapling"] {
        let (t, _) = tree(&wish(k, 9)).unwrap();
        let sk = t.skeleton.as_ref().unwrap();
        let wood: Vec<Vec3> = sk.limbs.iter().flat_map(|l| (0..=20).map(|i| l.point(l.length() * i as f32 / 20.0))).collect();
        let card = Kind::for_wish(&wish(k, 9)).unwrap().0.card * t.height;
        for five in t.leaves.near.chunks(4) {
            let p = t.leaves.points[five[0][2] as usize];
            let d = wood.iter().map(|w| w.distance(p)).fold(f32::MAX, f32::min);
            assert!(d < card * 1.1, "{k}: a card hangs {d:.2} m from the wood");
        }
    }
}
#[test]
fn plants_are_light() {
    for k in plants() {
        let (t, _) = plant(&wish(k, 1)).unwrap();
        let [near, middle, far] = count(&t);
        let most = match k { "grass" => 60, "ivy" => 600, "mushroom" => 900, _ => 300 };
        assert!(near <= most && middle < near && far < 20, "{k}: {near} / {middle} / {far}");
        if k == "mushroom" { assert_eq!(open_edges(&t.closed.1), 0); assert!(volume(&t.closed.0, &t.closed.1) > 0.0) }
        for (p, c) in t.leaves.points.iter().zip(&t.leaves.colors) { if p.z <= 0.0 { assert!(c[2] < 0.06, "{k}: the foot moves") } }
    }
}
#[test]
fn no_feet_above_a_card() {
    // the lower pictures end below the feet of the upper ones
    for i in [3, 4, 5, 7] { let (at, size) = crate::tree::cell(i); assert!(at.y + size.y < 0.4875, "cell {i}") }
    for k in ["grass", "daisy"] {
        let (t, _) = plant(&wish(k, 1)).unwrap();
        assert!(t.leaves.uvs.iter().all(|u| u.y < 0.4875 || u.y >= 0.5), "{k}");
    }
}
#[test]
fn a_patch_is_a_meadow() {
    let dir = std::env::temp_dir().join(format!("genga-patch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let many = |k: &str| {
        let (t, _) = plant(&wish(k, 1)).unwrap();
        let file = crate::godot::patch(&dir, k, &t, 10.0, None, 1).unwrap();
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        text.split("instance_count = ").nth(1).unwrap().lines().next().unwrap().parse::<usize>().unwrap()
    };
    let (grass, daisy) = (many("grass"), many("daisy"));
    std::fs::remove_dir_all(&dir).unwrap();
    // grass covers the ground, flowers leave room for it
    assert!((550..900).contains(&grass) && (80..200).contains(&daisy), "{grass} / {daisy}");
}
#[test]
fn wrong_wishes_say_why() {
    let why = |r: genga_core::Result<(Tree, crate::Pictures)>| r.err().unwrap().to_string();
    assert!(why(tree(&wish("oka", 1))).contains("oak"));
    assert!(why(tree(&Wish { age: 3.0, ..wish("oak", 1) })).contains("0 to 1"));
    assert!(why(plant(&wish("farn", 1))).contains("fern"));
}
