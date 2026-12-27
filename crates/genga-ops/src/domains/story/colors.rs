//! Colours out of a picture: at a point, of a figure, of a whole place.

use image::RgbImage;

pub type C = [f32; 3];
fn rgb(img: &RgbImage, x: u32, y: u32) -> C {
    img.get_pixel(x, y).0.map(|v| v as f32 / 255.0)
}
pub fn hex(c: C) -> String {
    let [r, g, b] = c.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}
/// Hue in degrees, saturation, value.
pub fn hsv(c: C) -> [f32; 3] {
    let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let d = hi - lo;
    let h = if d < 1e-5 { 0.0 } else if hi == c[0] { ((c[1] - c[2]) / d).rem_euclid(6.0) } else if hi == c[1] { (c[2] - c[0]) / d + 2.0 } else { (c[0] - c[1]) / d + 4.0 };
    [h * 60.0, if hi > 0.0 { d / hi } else { 0.0 }, hi]
}
fn far(a: C, b: C) -> f32 {
    // brightness counts less than hue: light and shadow of one thing belong together
    let l = |c: C| 0.3 * c[0] + 0.55 * c[1] + 0.15 * c[2];
    let (la, lb) = (l(a), l(b));
    let d: f32 = (0..3).map(|i| ((a[i] - la) - (b[i] - lb)).powi(2)).sum();
    (d + 0.35 * (la - lb).powi(2)).sqrt()
}
/// Groups of similar colours, the largest first, with their share of all.
pub fn groups(px: &[C], within: f32, most: usize) -> Vec<(C, f32)> {
    if px.is_empty() { return vec![] }
    // cells of a coarse grid, then the full ones gather their neighbours
    let mut cells: std::collections::BTreeMap<[u8; 3], (C, usize)> = Default::default();
    for c in px { let e = cells.entry(c.map(|v| (v * 15.99) as u8)).or_insert(([0.0; 3], 0)); (0..3).for_each(|i| e.0[i] += c[i]); e.1 += 1 }
    let mut cells: Vec<(C, usize)> = cells.into_values().map(|(c, n)| (c.map(|v| v / n as f32), n)).collect();
    cells.sort_by_key(|c| std::cmp::Reverse(c.1));
    let mut out: Vec<(C, usize, C, usize)> = vec![];
    for (c, n) in cells {
        match out.iter_mut().filter(|g| far(g.0, c) < within).min_by(|a, b| far(a.0, c).total_cmp(&far(b.0, c))) {
            Some(g) => { g.1 += n; if far(g.0, c) < within * 0.5 { (0..3).for_each(|i| g.2[i] += c[i] * n as f32); g.3 += n } }
            None => out.push((c, n, c.map(|v| v * n as f32), n)),
        }
    }
    out.sort_by_key(|g| std::cmp::Reverse(g.1));
    out.truncate(most);
    out.into_iter().map(|(_, n, sum, k)| (sum.map(|v| v / k as f32), n as f32 / px.len() as f32)).collect()
}
/// The colour of the thing at a place of the picture (0..1): of its light side, without the ink around it.
pub fn at(img: &RgbImage, p: [f32; 2], r: f32) -> C {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let r = (r * h).max(2.0);
    let (cx, cy) = (p[0] * w, p[1] * h);
    let mut px = vec![];
    for y in (cy - r).max(0.0) as u32..=((cy + r) as u32).min(img.height() - 1) { for x in (cx - r).max(0.0) as u32..=((cx + r) as u32).min(img.width() - 1) {
        if (x as f32 - cx).hypot(y as f32 - cy) <= r { px.push(rgb(img, x, y)) }
    } }
    let g = groups(&px, 0.10, 4);
    let Some(first) = g.first() else { return [0.5; 3] };
    // ink only when there is nothing else
    let main = g.iter().filter(|g| g.1 > 0.25).max_by(|a, b| (a.1 * if hsv(a.0)[2] < 0.16 { 0.4 } else { 1.0 }).total_cmp(&(b.1 * if hsv(b.0)[2] < 0.16 { 0.4 } else { 1.0 }))).unwrap_or(first).0;
    // the light side of the same thing
    let near: Vec<C> = px.into_iter().filter(|c| far(*c, main) < 0.12 && hsv(*c)[2] >= hsv(main)[2] - 0.04).collect();
    let mut v: Vec<f32> = near.iter().map(|c| hsv(*c)[2]).collect();
    v.sort_by(f32::total_cmp);
    let mid = v.get(v.len() * 3 / 5).copied().unwrap_or(0.0);
    let light: Vec<C> = near.into_iter().filter(|c| (hsv(*c)[2] - mid).abs() < 0.06).collect();
    if light.is_empty() { return main }
    std::array::from_fn(|i| light.iter().map(|c| c[i]).sum::<f32>() / light.len() as f32)
}
/// Is there any colour in it, or is it a black-and-white page?
pub fn grey(img: &RgbImage) -> bool {
    let n = (img.width() as usize * img.height() as usize / 20_000).max(1);
    let (mut all, mut some) = (0, 0);
    for p in img.pixels().step_by(n) { let c = p.0.map(|v| v as f32 / 255.0); all += 1; if c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]) > 0.09 { some += 1 } }
    some * 50 < all
}
/// The main colours of a picture and how much of it each covers.
pub fn palette(img: &RgbImage, n: usize) -> Vec<(C, f32)> {
    let step = ((img.width() as usize * img.height() as usize) / 60_000).max(1);
    let px: Vec<C> = img.pixels().step_by(step).map(|p| p.0.map(|v| v as f32 / 255.0)).collect();
    groups(&px, 0.13, n)
}
/// Where to measure hair, skin, eyes and clothes of somebody, guessed from the colours: the face is the
/// skin-coloured patch high up, hair is around it, clothes are below. Positions in the picture, 0..1.
pub fn body(img: &RgbImage, area: [f32; 4]) -> Vec<(&'static str, [f32; 2])> {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (gw, gh) = (72usize, 108usize);
    let to = |x: usize, y: usize| [area[0] + (area[2] - area[0]) * (x as f32 + 0.5) / gw as f32, area[1] + (area[3] - area[1]) * (y as f32 + 0.5) / gh as f32];
    let pick = |x: usize, y: usize| { let p = to(x, y); rgb(img, ((p[0] * w) as u32).min(img.width() - 1), ((p[1] * h) as u32).min(img.height() - 1)) };
    let skin = |c: C| { let [a, s, v] = hsv(c); (a < 42.0 || a > 350.0) && (0.08..0.62).contains(&s) && v > 0.45 && c[0] > c[2] + 0.04 };
    let grid: Vec<Vec<C>> = (0..gh).map(|y| (0..gw).map(|x| pick(x, y)).collect()).collect();
    // the largest patch of skin in the upper 60 %
    let mut seen = vec![vec![false; gw]; gh];
    let mut best: Vec<(usize, usize)> = vec![];
    for y0 in 0..gh * 3 / 5 { for x0 in 0..gw {
        if seen[y0][x0] || !skin(grid[y0][x0]) { continue }
        let (mut todo, mut patch) = (vec![(x0, y0)], vec![]);
        seen[y0][x0] = true;
        while let Some((x, y)) = todo.pop() {
            patch.push((x, y));
            for (u, v) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
                if u < gw && v < gh * 3 / 5 && !seen[v][u] && skin(grid[v][u]) && far(grid[v][u], grid[y][x]) < 0.09 { seen[v][u] = true; todo.push((u, v)) }
            }
        }
        // high and in the middle counts more than large
        let worth = |p: &Vec<(usize, usize)>| p.len() as f32 * (1.3 - p.iter().map(|q| q.1 as f32).sum::<f32>() / p.len().max(1) as f32 / gh as f32);
        if worth(&patch) > worth(&best) { best = patch }
    } }
    if best.len() < 10 { return vec![] }
    let (fx0, fx1) = (best.iter().map(|p| p.0).min().unwrap(), best.iter().map(|p| p.0).max().unwrap());
    let fy0 = best.iter().map(|p| p.1).min().unwrap();
    // the neck may hang on
    let fw = fx1 - fx0 + 1;
    let fy1 = best.iter().map(|p| p.1).max().unwrap().min(fy0 + fw * 7 / 5 * gh * ((area[2] - area[0]) * w) as usize / (gw * ((area[3] - area[1]) * h).max(1.0) as usize).max(1));
    let mid = (fx0 + fx1) / 2;
    let mut out = vec![];
    let face: Vec<(usize, usize)> = best.iter().copied().filter(|p| p.1 <= fy1).collect();
    let skin_at = face[face.len() / 2];
    let skin_c = grid[skin_at.1][skin_at.0];
    out.push(("skin", to(skin_at.0, skin_at.1)));
    // the colour that covers most of a region, and one place where it is
    let most = |cells: Vec<(usize, usize)>, not: &[C]| -> Option<(usize, usize)> {
        let v: Vec<(usize, usize)> = cells.into_iter().filter(|p| p.0 < gw && p.1 < gh && not.iter().all(|c| far(*c, grid[p.1][p.0]) > 0.07)).collect();
        let px: Vec<C> = v.iter().map(|p| grid[p.1][p.0]).collect();
        let g = groups(&px, 0.12, 1).first()?.0;
        // the one with most of its own kind around it
        v.iter().copied().max_by_key(|p| (0..25).filter(|k| { let (x, y) = ((p.0 + k % 5).wrapping_sub(2), (p.1 + k / 5).wrapping_sub(2)); x < gw && y < gh && far(grid[y][x], g) < 0.08 }).count())
    };
    let back: Vec<C> = groups(&(0..gh).flat_map(|y| [grid[y][0], grid[y][gw - 1]]).chain((0..gw).map(|x| grid[0][x])).collect::<Vec<_>>(), 0.1, 2).into_iter().filter(|g| g.1 > 0.3).map(|g| g.0).collect();
    let around: Vec<(usize, usize)> = (fy0.saturating_sub(fw / 2)..fy0 + (fy1 - fy0) / 3).flat_map(|y| (fx0.saturating_sub(fw / 5)..fx1 + fw / 5).map(move |x| (x, y))).collect();
    let mut not = back.clone();
    not.push(skin_c);
    if let Some(p) = most(around, &not) { out.push(("hair", to(p.0, p.1))) }
    // eyes: the richest dark spots in the middle of the face
    let hair_c = out.iter().find(|x| x.0 == "hair").map(|x| { let p = x.1; rgb(img, ((p[0] * w) as u32).min(img.width() - 1), ((p[1] * h) as u32).min(img.height() - 1)) });
    let (a, b) = (fy0 + (fy1 - fy0) * 3 / 10, fy0 + (fy1 - fy0) * 7 / 10);
    let eye = (a..=b).flat_map(|y| (fx0..=fx1).map(move |x| (x, y))).filter(|p| { let c = grid[p.1][p.0]; far(c, skin_c) > 0.14 && hair_c.is_none_or(|k| far(c, k) > 0.07) }).max_by(|p, q| { let v = |p: &(usize, usize)| { let [_, s, v] = hsv(grid[p.1][p.0]); s * v.sqrt() }; v(p).total_cmp(&v(q)) });
    if let Some(p) = eye { out.push(("eyes", to(p.0, p.1))) }
    let tall = (gh - fy1) as f32;
    let band = |a: f32, b: f32, wide: usize| -> Vec<(usize, usize)> { ((fy1 as f32 + tall * a) as usize..(fy1 as f32 + tall * b) as usize).flat_map(|y| (mid.saturating_sub(wide)..mid + wide).map(move |x| (x, y))).collect() };
    if let Some(h) = hair_c { not.push(h) }
    if let Some(p) = most(band(0.10, 0.36, fw / 2), &not) { out.push(("top", to(p.0, p.1))) }
    if tall > gh as f32 * 0.55 { if let Some(p) = most(band(0.48, 0.66, fw / 2), &not) { out.push(("bottom", to(p.0, p.1))) } }
    out
}

/// The word a painter would use for a colour.
pub fn name(h: &str) -> &'static str {
    let n = u32::from_str_radix(h.trim_start_matches('#'), 16).unwrap_or(0x888888);
    let [hue, sat, val] = hsv([(n >> 16) as u8, (n >> 8) as u8, n as u8].map(|v| v as f32 / 255.0));
    match () {
        _ if val < 0.2 => "black",
        _ if sat < 0.12 => if val > 0.88 { "white" } else if val > 0.6 { "light grey" } else { "grey" },
        _ if (15.0..50.0).contains(&hue) && val < 0.62 => if val < 0.35 { "dark brown" } else { "brown" },
        _ if (28.0..65.0).contains(&hue) => if sat < 0.35 { "cream" } else if hue > 45.0 { "yellow" } else { "golden" },
        _ if !(15.0..345.0).contains(&hue) => if val < 0.55 { "dark red" } else if sat < 0.5 { "pink" } else { "red" },
        _ if hue < 28.0 => "orange",
        _ if hue < 170.0 => if val < 0.45 { "dark green" } else { "green" },
        _ if hue < 200.0 => "turquoise",
        _ if hue < 255.0 => if val < 0.45 { "dark blue" } else if sat < 0.45 { "light blue" } else { "blue" },
        _ if hue < 300.0 => "purple",
        _ => "pink",
    }
}
/// Somebody of the cast in words: "a girl of 16, short black hair, green eyes, white shirt, blue skirt".
pub fn person(c: &serde_json::Map<String, serde_json::Value>) -> String {
    use genga_anime::character::{presets, spec::merge};
    let mut v = c.get("preset").and_then(|p| p.as_str()).and_then(|p| presets::cast().get(p).cloned()).unwrap_or(serde_json::json!({}));
    if let Some(o) = v["outfit"]["preset"].as_str().and_then(|p| presets::outfits().get(p).cloned()) { v["outfit"] = o }
    if let Some(o) = c.get("outfit").and_then(|o| o.as_str().or(o["preset"].as_str())).and_then(|p| presets::outfits().get(p).cloned()) { v["outfit"] = o }
    merge(&mut v, &serde_json::Value::Object(c.clone()));
    let (age, man) = (v["age"].as_f64().unwrap_or(17.0), v["gender"] == "male");
    let mut w = vec![format!("{} of {age:.0}", match (man, age < 18.0, age > 64.0) { (true, true, _) => "a boy", (false, true, _) => "a girl", (true, _, true) => "an old man", (false, _, true) => "an old woman", (true, ..) => "a man", _ => "a woman" })];
    let word = |k: &str| k.replace('_', " ");
    let hue = |x: &serde_json::Value| x["color"].as_str().map_or("", name);
    if let Some(h) = v["hair"]["style"].as_str().or(v["hair"].as_str()) { w.push(format!("{} {} hair", hue(&v["hair"]), word(h))) } else if v["hair"]["color"].is_string() { w.push(format!("{} hair", hue(&v["hair"]))) }
    if v["eyes"]["color"].is_string() { w.push(format!("{} eyes", hue(&v["eyes"]))) }
    for k in ["over", "top", "bottom"] { if let Some(x) = v["outfit"][k]["type"].as_str() { w.push(format!("{} {}", hue(&v["outfit"][k]), word(x))) } }
    w.into_iter().map(|x| x.trim().to_string()).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;
    /// a figure of plain colours with shadow and ink
    fn figure() -> RgbImage {
        RgbImage::from_fn(300, 600, |x, y| {
            let (u, v) = (x as f32 - 150.0, y as f32);
            let shadow = u > 20.0;
            let c = if u.hypot(v - 118.0) < 42.0 && v > 90.0 { if (v - 118.0).abs() < 8.0 && (10.0..24.0).contains(&u.abs()) { [40, 140, 90] } else if shadow { [230, 170, 150] } else { [255, 224, 206] } }
                else if u.hypot(v - 105.0) < 62.0 { if shadow { [120, 40, 60] } else { [190, 70, 100] } }
                else if u.abs() < 16.0 && v < 190.0 && v > 100.0 { [240, 200, 184] }
                else if u.abs() < 55.0 && (180.0..340.0).contains(&v) { if shadow { [40, 60, 120] } else { [70, 100, 190] } }
                else if u.abs() < 48.0 && (340.0..580.0).contains(&v) { [92, 80, 60] }
                else { return Rgb([235, 238, 240]) };
            Rgb(c)
        })
    }
    #[test]
    fn colors_of_a_figure() {
        let img = figure();
        let found = body(&img, [0.0, 0.0, 1.0, 1.0]);
        for (k, want) in [("skin", [255, 224, 206]), ("hair", [190, 70, 100]), ("eyes", [40, 140, 90]), ("top", [70, 100, 190]), ("bottom", [92, 80, 60])] {
            let p = found.iter().find(|x| x.0 == k).unwrap_or_else(|| panic!("no {k} in {found:?}")).1;
            let c = at(&img, p, 0.012);
            assert!((0..3).all(|i| (c[i] * 255.0 - want[i] as f32).abs() < 26.0), "{k}: {} at {p:?}", hex(c));
        }
        assert!(!grey(&img));
        assert!(grey(&RgbImage::from_fn(50, 50, |x, y| Rgb([((x * y) % 255) as u8; 3]))));
    }
}
