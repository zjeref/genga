//! parts <file.genga|glb> : connected pieces of the meshes
use genga_core::*;
fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let doc = if a[1].ends_with(".genga") { file::load(&a[1])?.doc } else { genga_io::import(&a[1], &Default::default())?.doc };
    for (n, m) in &doc.meshes {
        let mut index = std::collections::HashMap::<[i32; 3], u32>::new();
        let mut pts = vec![];
        let v: Vec<u32> = m.positions.iter().map(|p| *index.entry((*p * 50000.0).round().to_array().map(|x| x as i32)).or_insert_with(|| { pts.push(*p); pts.len() as u32 - 1 })).collect();
        let mut up: Vec<u32> = (0..pts.len() as u32).collect();
        fn top(up: &mut [u32], mut i: u32) -> u32 { while up[i as usize] != i { up[i as usize] = up[up[i as usize] as usize]; i = up[i as usize]; } i }
        let mut edges = std::collections::HashMap::<(u32, u32), u32>::new();
        for f in m.faces() { for i in 0..f.len() { let (x, y) = (v[f[i] as usize], v[f[(i + 1) % f.len()] as usize]); if x != y { *edges.entry((x.min(y), x.max(y))).or_default() += 1; let (x, y) = (top(&mut up, x), top(&mut up, y)); up[x.max(y) as usize] = x.min(y); } } }
        let mut boxes: IndexMap<u32, (usize, Aabb)> = IndexMap::new();
        for i in 0..pts.len() as u32 { let t = top(&mut up, i); let e = boxes.entry(t).or_insert((0, Aabb::EMPTY)); e.0 += 1; e.1.add(pts[i as usize]); }
        let mut b: Vec<_> = boxes.values().collect(); b.sort_by_key(|x| std::cmp::Reverse(x.0));
        let open = edges.values().filter(|c| **c == 1).count(); let multi = edges.values().filter(|c| **c > 2).count();
        println!("{n}: {} verts, {} places, {} pieces, {} edges, {open} open, {multi} more than two faces", m.vert_count(), pts.len(), b.len(), edges.len());
        for x in b.iter().take(12) { println!("   {} {:?} .. {:?}", x.0, x.1.min, x.1.max); }
    }
    Ok(())
}
