//! `recipe_sheets folder [recipe ...]`: pictures of recipes at their defaults and extremes, one row each.
//! `recipe_sheets thumbs folder`: the small pictures for the library, as they are built into the program.
//! `recipe_sheets finished folder [triangles recipe ...]`: every thing as it is built, and beside it what asset.finish makes of it.
//! `recipe_sheets nature folder`: the same for trees, plants and rocks; they belong into genga-gui/src/editors/assets/nature.

use genga_core::*;
use genga_ops::{Session, domains::recipe, pictures};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (dir, names) = args.split_first().expect("folder [recipe ...]");
    let (all, bad) = recipe::library();
    bad.iter().for_each(|b| println!("{b}"));
    let mut s = Session::with(Doc::empty());
    if dir == "thumbs" {
        for (r, _) in &all {
            let i = recipe::picture(&mut s, r, 192, 144);
            let name: String = r.recipe.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
            let mut b = std::io::Cursor::new(vec![]);
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut b, 88).encode_image(&image::DynamicImage::ImageRgba8(i).to_rgb8()).unwrap();
            std::fs::write(format!("{}/{name}.jpg", names[0]), b.into_inner()).unwrap();
        }
        return;
    }
    if dir == "nature" {
        let trees = ["oak", "birch", "pine", "spruce", "willow", "palm", "dead", "sapling"].map(|k| ("nature.tree", k));
        let plants = ["bush", "fern", "grass", "tall_grass", "daisy", "poppy", "cornflower", "ivy", "mushroom", "wheat"].map(|k| ("nature.plant", k));
        let rocks = ["boulder", "slab", "pebbles", "stalagmite", "crystal"].map(|k| ("nature.rock", k));
        for (op, kind) in trees.into_iter().chain(plants).chain(rocks) {
            let mut made = Session::with(Doc::empty());
            if let Err(e) = made.call(op, serde_json::json!({ "kind": kind })) {
                println!("{op} {kind}: {e}");
                continue;
            }
            let focus = made.doc.objects.iter().filter(|(_, o)| o.data.is_geometry()).map(|x| x.0.clone()).collect();
            let i = pictures::shot(&mut s, &made.doc, &pictures::Shot { width: 192, height: 144, samples: 64, focus, ..Default::default() });
            let mut b = std::io::Cursor::new(vec![]);
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut b, 88).encode_image(&image::DynamicImage::ImageRgba8(i).to_rgb8()).unwrap();
            std::fs::write(format!("{}/{kind}.jpg", names[0]), b.into_inner()).unwrap();
        }
        return;
    }
    if dir == "finished" {
        let (n, across) = (170, 5);
        let list: Vec<_> = all.iter().filter(|(r, _)| !r.inputs.contains_key("piece") && (names.len() < 3 || names[2..].contains(&r.recipe))).collect();
        let faces: usize = names.get(1).map_or(5000, |n| n.parse().expect("triangles"));
        let mut sheet = image::RgbaImage::new(n * 2 * across + 6 * across, (n + 6) * (list.len() as u32).div_ceil(across));
        for (k, (r, _)) in list.into_iter().enumerate() {
            let k = k as u32;
            let mut made = Session::with(Doc::empty());
            let root = made.call("recipe.run", serde_json::json!({ "name": r.recipe })).unwrap().result["objects"][0]["name"].as_str().unwrap().to_string();
            let look = |s: &mut Session, d: &Doc| {
                let focus = d.objects.iter().filter(|(_, o)| o.data.is_geometry() && !o.hide_render).map(|x| x.0.clone()).collect();
                pictures::shot(s, d, &pictures::Shot { width: n, height: n, samples: 32, focus, ..Default::default() })
            };
            let (x, y) = (k % across * (n * 2 + 6), k / across * (n + 6));
            let i = look(&mut s, &made.doc);
            image::imageops::replace(&mut sheet, &i, x as i64, y as i64);
            let t = std::time::Instant::now();
            match made.call("asset.finish", serde_json::json!({ "objects": root, "faces": faces })) {
                Ok(a) => {
                    let i = look(&mut s, &made.doc);
                    image::imageops::replace(&mut sheet, &i, (x + n) as i64, y as i64);
                    let c = made.call("asset.check", serde_json::json!({ "object": a.result["object"] })).unwrap().result;
                    let wrong: Vec<String> = c["wrong"].as_array().unwrap().iter().map(|w| w["text"].to_string()).collect();
                    println!("{:2} {:14} {:4.1} s {:5} triangles  {}  {}", k + 1, r.recipe, t.elapsed().as_secs_f32(), c["model"]["triangles"], wrong.join("; "), a.warnings.join("; "));
                }
                Err(e) => println!("{:2} {:14} FAILS: {e}", k + 1, r.recipe),
            }
        }
        sheet.save(format!("{}/finished.png", names[0])).unwrap();
        return;
    }
    let mut rows = vec![];
    let columns = 6;
    for (r, _) in all.iter().filter(|(r, _)| names.is_empty() || names.contains(&r.recipe)) {
        let t = std::time::Instant::now();
        let mut row = vec![];
        for (what, inputs) in recipe::extremes(r).into_iter().take(columns) {
            let label = if row.is_empty() { r.recipe.clone() } else { what.trim_start_matches("the ").replace(" values", "") };
            match recipe::build(r, &inputs, "It") {
                Ok(d) => {
                    let focus: Vec<String> = d.objects.iter().filter(|(_, o)| o.data.is_geometry()).map(|x| x.0.clone()).collect();
                    let mut e = Session::with(d.clone());
                    let faces: usize = e.eval().objects.values().filter_map(|o| o.mesh.as_ref()).map(|m| m.face_count()).sum();
                    row.push((format!("{label} {}k", faces / 1000), pictures::shot(&mut s, &d, &pictures::Shot { width: 230, height: 230, samples: 32, focus, ..Default::default() })));
                }
                Err(e) => {
                    println!("{} with {what}: {e}", r.recipe);
                    row.push((format!("{label} FAILS"), image::RgbaImage::from_pixel(230, 230, image::Rgba([90, 30, 30, 255]))));
                }
            }
        }
        while row.len() < columns {
            row.push((String::new(), image::RgbaImage::from_pixel(230, 230, image::Rgba([24, 25, 28, 255]))));
        }
        println!("{:16} {:.1} s", r.recipe, t.elapsed().as_secs_f32());
        rows.push(row);
    }
    for (i, c) in rows.chunks(5).enumerate() {
        let pics: Vec<_> = c.iter().flatten().cloned().collect();
        pictures::store(&pictures::sheet(&pics, columns), Some(&format!("{dir}/recipes-{}.png", i + 1)), "").unwrap();
    }
}
