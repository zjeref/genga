//! `grow <kind> <folder> [seed] [height] [pixels]`: one tree with all its files for Godot, and what it weighs.

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, d: f32| a.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(d);
    let w = genga_nature::Wish { kind: a[0].clone(), seed: number(2, 1.0) as u64, height: a.get(3).and_then(|v| v.parse().ok()), pixels: number(4, 512.0) as usize, ..a.get(5).filter(|t| t.starts_with('{')).map(|t| serde_json::from_str(t).expect("a wish as JSON")).unwrap_or_default() };
    let start = std::time::Instant::now();
    if genga_nature::grounds().contains(&a[0].as_str()) && a.get(5).is_some_and(|x| x == "ground") {
        let g = genga_nature::ground(&a[0], w.seed, w.pixels, None).unwrap();
        genga_nature::godot::ground(std::path::Path::new(&a[1]), &format!("ground_{}", a[0]), &g, number(3, 10.0)).unwrap();
        println!("{} in {:.1} s", a[0], start.elapsed().as_secs_f32());
        return;
    }
    let (t, p) = genga_nature::make(&w).unwrap_or_else(|e| panic!("{e}"));
    let grown = start.elapsed().as_secs_f32();
    let folder = std::path::Path::new(&a[1]);
    genga_nature::godot::write(folder, &a[0], &t, &p).unwrap();
    if t.wood.near.is_empty() && a[0] != "ivy" { genga_nature::godot::patch(folder, &a[0], &t, 10.0, None, 1).unwrap(); }
    let mut edges = std::collections::HashMap::new();
    for t in &t.closed.1 { for (x, y) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] { *edges.entry((x, y)).or_insert(0) += 1 } }
    let open = edges.iter().filter(|((x, y), n)| **n != 1 || edges.get(&(*y, *x)) != Some(&1)).count();
    println!("near {} + {}, middle {} + {}, far {} + {}; {} limbs; {} open edges; grown in {grown:.1} s, written in {:.1} s", t.wood.near.len(), t.leaves.near.len(), t.wood.middle.len(), t.leaves.middle.len(), t.wood.far.len(), t.leaves.far.len(), t.skeleton.as_ref().map_or(0, |s| s.limbs.len()), open, start.elapsed().as_secs_f32() - grown);
}
