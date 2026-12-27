use super::{draw::{Drawn, KINDS, page}, *};

/// How much two outlines cover of each other.
fn same(a: &[[f32; 2]], b: &[[f32; 2]]) -> f32 {
    let (mut both, mut any) = (0, 0);
    for y in 0..100 {
        for x in 0..100 {
            let p = [(x as f32 + 0.5) / 100.0, (y as f32 + 0.5) / 100.0];
            let (i, j) = (grid::inside(a, p), grid::inside(b, p));
            both += (i && j) as u32;
            any += (i || j) as u32;
        }
    }
    both as f32 / any.max(1) as f32
}
struct Marks { panels: bool, order: bool, bubbles: (usize, usize, usize) }
fn compare(d: &Drawn, p: &Page) -> Marks {
    let at: Vec<Option<usize>> = d.panels.iter().map(|w| (0..p.panels.len()).find(|i| same(w, &p.panels[*i].corners) > 0.8)).collect();
    let panels = p.panels.len() == d.panels.len() && at.iter().all(|a| a.is_some());
    let order = panels && at.iter().enumerate().all(|(i, a)| *a == Some(i));
    let (mut right, mut total) = (0, 0);
    for (w, a) in d.bubbles.iter().zip(&at) {
        total += w.len();
        let Some(f) = a.map(|a| &p.panels[a].bubbles) else { continue };
        right += w.iter().enumerate().filter(|(k, m)| f.get(*k).is_some_and(|b| b.area[0] < m[0] && b.area[2] > m[0] && b.area[1] < m[1] && b.area[3] > m[1])).count();
    }
    Marks { panels, order, bubbles: (right, total, p.panels.iter().map(|p| p.bubbles.len()).sum()) }
}

/// GENGA_MANGA=<folder> writes what was found for every kind; GENGA_KIND picks one, GENGA_SEEDS says how many of each.
#[test]
fn drawn_pages_are_read_right() {
    let folder = std::env::var("GENGA_MANGA").ok();
    let only = std::env::var("GENGA_KIND").ok();
    let seeds: u64 = std::env::var("GENGA_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(2);
    let mut table = String::new();
    let (mut pages, mut good) = (0, 0);
    let mut bad = vec![];
    for k in KINDS.iter().filter(|k| only.as_ref().is_none_or(|o| o == *k)) {
        let (mut a, mut b, mut c) = (0, 0, (0, 0, 0));
        use rayon::prelude::*;
        let all: Vec<(Drawn, Page)> = (0..seeds).into_par_iter().map(|seed| { let d = page(k, seed); let p = read(&d.img, d.dir, None); (d, p) }).collect();
        for (seed, (d, p)) in all.into_iter().enumerate() {
            let m = compare(&d, &p);
            (a, b) = (a + m.panels as usize, b + m.order as usize);
            c = (c.0 + m.bubbles.0, c.1 + m.bubbles.1, c.2 + m.bubbles.2);
            if !m.order { bad.push(format!("{k} {seed}: {} panels of {}", p.panels.len(), d.panels.len())) }
            if let Some(f) = &folder { marked(&d.img, &p).save(format!("{f}/{}_{seed}.png", k.replace(' ', "_"))).unwrap() }
        }
        pages += seeds as usize;
        good += b;
        table.push_str(&format!("{k:20} panels {a}/{seeds}  order {b}/{seeds}  bubbles {}/{} (found {})\n", c.0, c.1, c.2));
    }
    println!("{table}{good} of {pages} pages right\n{}", bad.join("\n"));
    assert!(good as f32 >= 0.9 * pages as f32, "{table}\n{}", bad.join("\n"));
}
#[test]
fn odd_pages_do_no_harm() {
    for (w, h) in [(1, 1), (3000, 40), (40, 3000), (33, 33)] {
        for c in [0u8, 128, 255] {
            for d in [Direction::Rtl, Direction::Webtoon] { read(&RgbImage::from_pixel(w, h, image::Rgb([c; 3])), d, None); }
        }
    }
    let mut r = genga_core::Rng::new(3);
    let noise = RgbImage::from_fn(500, 700, |_, _| image::Rgb([r.next_u32() as u8; 3]));
    read(&noise, Direction::Rtl, None);
}
/// The page, small, with what was found.
fn marked(img: &RgbImage, p: &Page) -> RgbImage {
    let k = 700.0 / img.width().max(img.height() / 3) as f32;
    let mut c = draw::Canvas { img: imageops::resize(img, (img.width() as f32 * k) as u32, (img.height() as f32 * k) as u32, imageops::FilterType::Triangle) };
    let (w, h) = (c.img.width() as f32, c.img.height() as f32);
    for (i, q) in p.panels.iter().enumerate() {
        let s: Vec<[f32; 2]> = q.corners.iter().map(|c| [c[0] * w, c[1] * h]).collect();
        c.outline(&s, 5.0, match q.border { Border::Framed => [230, 30, 30], Border::Open => [30, 90, 230], Border::Inset => [200, 30, 200] });
        // as many ticks as its number
        for n in 0..=i { let x = q.area()[0] * w + 12.0 + n as f32 * 9.0; let y = q.area()[3] * h; c.line([x, y - 30.0], [x, y - 12.0], 5.0, [230, 30, 30]) }
        for (j, b) in q.bubbles.iter().enumerate() {
            let a = b.area;
            c.outline(&[[a[0] * w, a[1] * h], [a[2] * w, a[1] * h], [a[2] * w, a[3] * h], [a[0] * w, a[3] * h]], 2.0 + 2.0 * j as f32, [20, 160, 60]);
        }
    }
    c.img
}
/// GENGA_PAGES=<files or folders, split by :> GENGA_MANGA=<folder for the marked pages> GENGA_DIR=ltr GENGA_ONLY=2-5
#[test]
#[ignore = "a tool to look at real pages"]
fn look_at_pages() {
    let files: Vec<std::path::PathBuf> = std::env::var("GENGA_PAGES").unwrap().split(':').map(Into::into).collect();
    let out = std::env::var("GENGA_MANGA").unwrap();
    let dir: Direction = serde_json::from_value(serde_json::json!(std::env::var("GENGA_DIR").unwrap_or("rtl".into()))).unwrap();
    let (a, b) = std::env::var("GENGA_ONLY").ok().and_then(|o| o.split_once('-').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap()))).unwrap_or((1, 999));
    let mut n = 0;
    files::pages(&files, &mut |s| {
        n += 1;
        if n < a { return Ok(true) }
        let t = std::time::Instant::now();
        let p = read(&s.img, dir, None);
        println!("{n} {} {}x{}: {} panels, {} bubbles, {:.1} s", s.part.unwrap_or(s.file.file_name().unwrap().to_string_lossy().into()), s.img.width(), s.img.height(), p.panels.len(), p.panels.iter().map(|p| p.bubbles.len()).sum::<usize>(), t.elapsed().as_secs_f32());
        marked(&s.img, &p).save(format!("{out}/{n:03}.png")).unwrap();
        Ok(n < b)
    }).unwrap();
}
