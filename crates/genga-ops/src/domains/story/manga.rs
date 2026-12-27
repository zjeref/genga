//! Manga pages: cut into panels, shown, corrected, read, and turned into a script.

use super::{board::*, data::*};
use crate::*;
use image::{RgbImage, imageops};
use genga_anime::{act::mood, manga::{self, Border, Direction, Page, Panel, files}, shot::{Angle, Size}};
use genga_core::*;
use rayon::prelude::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// Read the pages of a manga, comic or webtoon: finds the panels and speech bubbles, puts them into reading order and names them, "p3.5" is panel 5 of page 3. The answer has pictures of the pages with the numbers drawn on. Look at every page: is each panel framed, is the order right? manga.fix corrects it. Then read the panels (manga.panel shows them large) and write down with manga.read what is in them.
///
/// Begins a story (story.info) if the document has none.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OpenManga {
    /// pictures in their order, .cbz, .pdf, or folders with them
    files: Names,
    /// "rtl" as in Japan (default), "ltr" for western comics and mirrored prints, "webtoon" for one long strip
    direction: Option<Direction>,
    /// every picture shows two pages side by side; default: when it is wider than high
    double: Option<bool>,
    /// only these of what the files hold: first and last, counted from 1
    pages: Option<[usize; 2]>,
    /// put them behind the pages that are there
    #[serde(default)]
    add: bool,
    /// forget the pages that are there and what was read in them
    #[serde(default)]
    again: bool,
    title: Option<String>,
}
fn open(s: &mut Session, p: OpenManga) -> Result<Value> {
    let list = p.files.list().iter().map(|f| kept(s, f).map(|k| s.doc.resolve_path(&k))).collect::<Result<Vec<_>>>()?;
    if list.is_empty() { return Err(Error::invalid("`files` is empty: pass pictures, a .cbz, a .pdf or a folder")) }
    let mut t = match find(s)? {
        Some(t) => t,
        None => {
            let title = p.title.clone().unwrap_or_else(|| list[0].file_stem().map_or("Manga".into(), |n| n.to_string_lossy().replace('_', " ")));
            Story { folder: house(s, &title)?, title, ..Default::default() }
        }
    };
    if !p.add && !p.again && t.pages.iter().flat_map(|l| &l.panels).any(|d| d.read.is_some()) {
        return Err(Error::invalid(format!("this story has {} pages already, and what was read in them would be lost: \"add\": true puts the new ones behind them, \"again\": true begins again", t.pages.len())));
    }
    if let Some(n) = p.title { t.title = n }
    if !p.add { t.pages.clear() }
    if let Some(d) = p.direction {
        if d != t.direction && !t.pages.is_empty() { return Err(Error::invalid("the pages that are there are read in another direction; one story has one direction")) }
        t.direction = d;
    }
    let dir = t.direction;
    let first = t.pages.len();
    let [from, to] = p.pages.unwrap_or([1, usize::MAX]);
    if from == 0 || to < from { return Err(Error::invalid(format!("pages [{from}, {to}]: the first and the last page, counted from 1"))) }
    let mut n = 0;
    let mut slices: Option<RgbImage> = None;
    let mut wait: Vec<RgbImage> = vec![];
    let folder = s.doc.resolve_path(&t.folder);
    let read_all = |s: &mut Session, t: &mut Story, wait: &mut Vec<RgbImage>| -> Result<()> {
        s.progress(0.5, &format!("page {}", t.pages.len() + wait.len()))?;
        let at = t.pages.len();
        let made = std::mem::take(wait).into_par_iter().enumerate().map(|(i, img)| {
            let file = format!("pages/{:03}.png", at + i + 1);
            write(&img, &folder.join(&file))?;
            Ok((file, manga::read(&img, dir, p.double)))
        }).collect::<Result<Vec<(String, Page)>>>()?;
        for (file, page) in made {
            t.pages.push(Leaf { file: format!("{}{file}", t.folder), double: page.double, panels: page.panels.into_iter().map(|panel| Drawn { panel, read: None }).collect() });
        }
        Ok(())
    };
    files::pages(&list, &mut |src| {
        n += 1;
        if n < from { return Ok(true) }
        if n > to { return Ok(false) }
        // a webtoon comes in slices that may cut through a drawing
        if let Some(a) = slices.take() {
            if files::continues(&a, &src.img, dir) { slices = Some(files::below(&a, &src.img)); return Ok(true) }
            wait.push(a);
        }
        if dir == Direction::Webtoon { slices = Some(src.img) } else { wait.push(src.img) }
        if wait.len() >= 6 { read_all(s, &mut t, &mut wait)? }
        Ok(true)
    })?;
    wait.extend(slices);
    if !wait.is_empty() { read_all(s, &mut t, &mut wait)? }
    if t.pages.len() == first { return Err(Error::invalid(format!("the files hold {n} pages, none of them from {from} on"))) }
    put(s, &t)?;
    let empty: Vec<String> = (first..t.pages.len()).filter(|i| t.pages[*i].panels.is_empty()).map(|i| format!("{}", i + 1)).collect();
    if !empty.is_empty() { s.note(format!("nothing was found on page {}: give the panels with manga.fix {{\"page\": {}, \"panels\": [[left, top, right, bottom], ...]}}", empty.join(", "), empty[0])) }
    let (shown, left) = sheets(s, &t, first, 12)?;
    let mut out = json!({ "story": t.title, "folder": s.doc.resolve_path(&t.folder), "direction": dir, "pages": counts(&t, first), "panels": t.pages[first..].iter().map(|l| l.panels.len()).sum::<usize>(), "pictures": shown });
    if left > 0 { out["not_shown"] = json!(format!("{left} more pages; manga.page {{\"pages\": [{}, ...]}} shows them", t.pages.len() - left + 1)) }
    out["next"] = json!("look at every page: wrong panels or a wrong order are corrected by manga.fix; then manga.panel {\"page\": 1} shows the panels large, and manga.read keeps what is in them");
    Ok(out)
}
fn counts(t: &Story, from: usize) -> Vec<String> {
    t.pages.iter().enumerate().skip(from).map(|(i, l)| format!("page {}: {} panels, {} bubbles{}", i + 1, l.panels.len(), l.panels.iter().map(|d| d.panel.bubbles.len()).sum::<usize>(), if l.double { ", two pages" } else { "" })).collect()
}
/// Pages with their numbers, three on one picture; `most` pages. Returns the files and how many pages are left.
fn sheets(s: &mut Session, t: &Story, from: usize, most: usize) -> Result<(Vec<Value>, usize)> {
    let n = t.pages.len();
    let shown: Vec<usize> = (from..n.min(from + most)).collect();
    let mut out = vec![];
    let across = if t.direction == Direction::Webtoon { 4 } else { 3 };
    for group in shown.chunks(across) {
        let mut pics = group.iter().map(|i| marked(s, t, *i, 1100, true)).collect::<Result<Vec<_>>>()?;
        // manga pages lie as in the book
        if t.direction == Direction::Rtl { pics.reverse() }
        let (w, h) = (pics.iter().map(|p| p.width() + 12).sum::<u32>() + 12, pics.iter().map(|p| p.height()).max().unwrap_or(1) + 24);
        let mut b = Board::new(w, h, [58, 60, 66]);
        let mut x = 12;
        for p in &pics { b.picture(p, x, 12); x += p.width() as i64 + 12 }
        let name = format!("{}look/pages_{}-{}.jpg", t.folder, group[0] + 1, group[group.len() - 1] + 1);
        out.push(json!(save(s, &b.done(), &name)?));
    }
    Ok((out, n - from - shown.len()))
}
/// A page with frames and numbers around its panels and bubbles.
fn marked(s: &Session, t: &Story, page: usize, high: u32, title: bool) -> Result<RgbImage> {
    let l = &t.pages[page];
    let img = load(s, &l.file)?;
    let small = if t.direction == Direction::Webtoon { fit(&img, high / 2, u32::MAX / 4) } else { fit(&img, 4 * high, high) };
    let (w, h) = (small.width() as f32, small.height() as f32);
    let top = if title { 30.0 } else { 0.0 };
    let mut b = Board::new(small.width(), small.height() + top as u32, [58, 60, 66]);
    b.picture(&small, 0, top as i64);
    if title { b.write(&format!("page {}", page + 1), w / 2.0, 14.0, 20.0, [255; 3]) }
    let at = |p: [f32; 2]| [p[0] * w, p[1] * h + top];
    let size = (h.min(w * 1.5) / 40.0).clamp(12.0, 30.0);
    for d in &l.panels {
        for x in &d.panel.bubbles {
            let [a, c] = [at([x.area[0], x.area[1]]), at([x.area[2], x.area[3]])];
            b.canvas.outline(&[a, [c[0], a[1]], c, [a[0], c[1]]], (size / 9.0).max(1.5), GREEN);
        }
    }
    for d in &l.panels { b.canvas.outline(&d.panel.corners.iter().map(|c| at(*c)).collect::<Vec<_>>(), (size / 6.0).max(2.0), if d.panel.border == Border::Framed { RED } else { BLUE }) }
    for (i, d) in l.panels.iter().enumerate() {
        let r = d.panel.area();
        let text = format!("{}", i + 1);
        // where reading begins, a little inside
        let plate = wide(&text) * size * 1.3 + size * 0.65;
        let [x, y] = if t.direction == Direction::Rtl { let c = corner(&d.panel, true); let p = at(c); [p[0] - plate - 2.0, p[1] + 2.0] } else { let p = at(corner(&d.panel, false)); [p[0] + 2.0, p[1] + 2.0] };
        b.plate(&text, x.clamp(0.0, w - plate), y.min(at([0.0, r[3]])[1] - size), size * 1.3, if d.panel.border == Border::Framed { RED } else { BLUE });
    }
    Ok(b.done())
}
/// The upper corner on one side.
fn corner(p: &Panel, right: bool) -> [f32; 2] {
    let r = p.area();
    let want = [if right { r[2] } else { r[0] }, r[1]];
    *p.corners.iter().min_by(|a, b| { let d = |c: &[f32; 2]| (c[0] - want[0]).abs() + (c[1] - want[1]).abs(); d(a).total_cmp(&d(b)) }).unwrap_or(&want)
}

/// Show pages with the numbers of their panels, one picture per page, large enough to read most of the text.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShowPage {
    /// counted from 1
    page: Option<usize>,
    /// several, at most 12
    pages: Option<Vec<usize>>,
    /// without frames and numbers
    #[serde(default)]
    plain: bool,
}
fn show_page(s: &mut Session, p: ShowPage) -> Result<Value> {
    let t = pages(s)?;
    let mut list = p.pages.unwrap_or_default();
    list.extend(p.page);
    if list.is_empty() { list.push(1) }
    if list.len() > 12 { return Err(Error::invalid(format!("{} pages at once are too many to look at; at most 12", list.len()))) }
    let mut out = vec![];
    for n in &list {
        let i = nth(&t, *n)?;
        let img = if p.plain { load(s, &t.pages[i].file)? } else { marked(s, &t, i, 1700, false)? };
        out.push(json!(save(s, &img, &format!("{}look/page_{n}.jpg", t.folder))?));
    }
    Ok(json!({ "pages": list.iter().map(|n| counts(&t, 0)[n - 1].clone()).collect::<Vec<_>>(), "pictures": out }))
}
fn pages(s: &Session) -> Result<Story> {
    let t = get(s)?;
    if t.pages.is_empty() { return Err(Error::invalid("this story has no manga pages; manga.open {\"files\": \"chapter1.cbz\"} reads them")) }
    Ok(t)
}
fn nth(t: &Story, n: usize) -> Result<usize> {
    n.checked_sub(1).filter(|i| *i < t.pages.len()).ok_or_else(|| Error::invalid(format!("there is no page {n}; there are {}, counted from 1", t.pages.len())))
}

/// Show panels in full size, one picture each, with the bubbles numbered in reading order. This is what to read the text from. A figure or bubble that sticks out of its panel is shown too; what belongs to other panels is paler.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShowPanel {
    /// "p3.5", or several
    panel: Option<Names>,
    /// all panels of this page
    page: Option<usize>,
    /// without the numbers of the bubbles
    #[serde(default)]
    plain: bool,
}
fn show_panel(s: &mut Session, p: ShowPanel) -> Result<Value> {
    let t = pages(s)?;
    let mut list = p.panel.iter().flat_map(|n| n.list()).map(|n| t.panel(n)).collect::<Result<Vec<_>>>()?;
    if let Some(n) = p.page { let i = nth(&t, n)?; list.extend((0..t.pages[i].panels.len()).map(|k| (i, k))) }
    if list.is_empty() { return Err(Error::invalid("which panel? {\"panel\": \"p3.5\"}, or all of a page: {\"page\": 3}")) }
    if list.len() > 16 { return Err(Error::invalid(format!("{} panels at once are too many to look at; at most 16", list.len()))) }
    let mut out = vec![];
    let mut files = vec![];
    let mut img: Option<(usize, RgbImage)> = None;
    for (i, k) in list {
        if img.as_ref().is_none_or(|x| x.0 != i) { img = Some((i, load(s, &t.pages[i].file)?)) }
        let c = crop(&t, i, k, &img.as_ref().unwrap().1, !p.plain);
        let file = save(s, &c.0, &format!("{}look/{}.jpg", t.folder, id(i, k)))?;
        let d = &t.pages[i].panels[k];
        let mut v = json!({ "panel": id(i, k), "bubbles": d.panel.bubbles.len(), "share_of_page": super::super::num((d.panel.size() * 100.0).round() / 100.0) });
        if let Some(r) = &d.read { v["read"] = json!(r) }
        out.push(v);
        files.push(json!(file));
    }
    Ok(json!({ "panels": out, "pictures": files }))
}
/// A panel cut out of its page, with what sticks out of it. Also says where the panel itself lies in the picture, in pixels.
pub fn crop(t: &Story, i: usize, k: usize, img: &RgbImage, numbers: bool) -> (RgbImage, [f32; 4]) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let panel = &t.pages[i].panels[k].panel;
    let own = panel.area();
    let mut r = own;
    for b in &panel.bubbles { let a = b.area; r = [r[0].min(a[0]), r[1].min(a[1]), r[2].max(a[2]), r[3].max(a[3])] }
    let m = 0.012 * w;
    let (x0, y0) = ((r[0] * w - m).max(0.0) as u32, (r[1] * h - m).max(0.0) as u32);
    let (x1, y1) = (((r[2] * w + m) as u32).min(img.width()), ((r[3] * h + m) as u32).min(img.height()));
    let mut part = imageops::crop_imm(img, x0, y0, (x1 - x0).max(1), (y1 - y0).max(1)).to_image();
    let inside = |x: f32, y: f32| panel.holds(x, y) || panel.bubbles.iter().any(|b| x > b.area[0] && x < b.area[2] && y > b.area[1] && y < b.area[3]);
    let others: Vec<&Panel> = t.pages[i].panels.iter().enumerate().filter(|(j, _)| *j != k).map(|(_, d)| &d.panel).collect();
    for (x, y, c) in part.enumerate_pixels_mut() {
        let (u, v) = ((x + x0) as f32 / w, (y + y0) as f32 / h);
        if !inside(u, v) && others.iter().any(|o| o.holds(u, v)) { c.0 = c.0.map(|q| 200 + q / 5) }
    }
    let place = [own[0] * w - x0 as f32, own[1] * h - y0 as f32, own[2] * w - x0 as f32, own[3] * h - y0 as f32];
    if !numbers || panel.bubbles.is_empty() { return (part, place) }
    let size = (part.height().min(part.width()) as f32 / 18.0).clamp(14.0, 34.0);
    let (pw, ph) = (part.width() as f32, part.height() as f32);
    let mut b = Board::on(part);
    for (n, x) in panel.bubbles.iter().enumerate() {
        let a = x.area;
        let r = [a[0] * w - x0 as f32, a[1] * h - y0 as f32, a[2] * w - x0 as f32, a[3] * h - y0 as f32];
        b.canvas.outline(&[[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]], 2.0, GREEN);
        // in the corner, where a round bubble has no letters
        b.plate(&format!("{}", n + 1), (r[2] - size * 0.6).clamp(0.0, pw - size), (r[1] - size * 0.5).clamp(0.0, ph - size), size, GREEN);
    }
    (b.done(), place)
}

/// Correct the panels of a page after looking at it. Several things can be done in one call; the numbers are always those of the picture you have seen. What was read in a panel stays with it, and lines of the script that name a panel get its new number.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Fix {
    /// counted from 1
    page: usize,
    /// panels that are none
    remove: Option<Vec<usize>>,
    /// panels that are one: [[2, 3]]
    merge: Option<Vec<Vec<usize>>>,
    /// panels that are two
    split: Option<Vec<Split>>,
    /// panels that were missed, as [left, top, right, bottom] or as corners [[x, y], ...], from 0 to 1 of the page
    add: Option<Vec<Outline>>,
    /// all panels of the page anew, in reading order, each like in `add`
    panels: Option<Vec<Outline>>,
    /// all panels in reading order, by their numbers now: [2, 1, 3]. With `split` or `add` first look at the page again
    order: Option<Vec<usize>>,
    /// two pages side by side, or not: finds the panels again
    double: Option<bool>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Split {
    panel: usize,
    /// "columns": the cut goes from top to bottom; "rows": from side to side
    into: Into_,
    /// where, 0 to 1 of the panel from the left or the top; default the middle
    at: Option<f32>,
    /// where the cut ends at the bottom or the right side, when it is slanted
    to: Option<f32>,
}
#[derive(Clone, Copy, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Into_ { Columns, Rows }
#[derive(Clone, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "expected [left, top, right, bottom] or corners [[x, y], ...], numbers from 0 to 1")]
enum Outline { Box([f32; 4]), Corners(Vec<[f32; 2]>) }
impl Outline {
    fn corners(&self) -> Result<Vec<[f32; 2]>> {
        let c = match self { Outline::Box([l, t, r, b]) => vec![[*l, *t], [*r, *t], [*r, *b], [*l, *b]], Outline::Corners(c) => c.clone() };
        let r = manga::bounds(&c);
        if c.len() < 3 || c.iter().flatten().any(|v| !v.is_finite()) || r[0] < -0.02 || r[1] < -0.02 || r[2] > 1.02 || r[3] > 1.02 || r[2] - r[0] < 0.01 || r[3] - r[1] < 0.005 {
            return Err(Error::invalid(format!("a panel goes from 0 to 1 of the page: [left, top, right, bottom] like [0.05, 0.05, 0.95, 0.4], not {}", json!(c))));
        }
        Ok(c.iter().map(|p| p.map(|v| v.clamp(0.0, 1.0))).collect())
    }
}
fn fix(s: &mut Session, p: Fix) -> Result<Value> {
    let mut t = pages(s)?;
    let i = nth(&t, p.page)?;
    let n = t.pages[i].panels.len();
    let good = |k: usize| k.checked_sub(1).filter(|k| *k < n).ok_or_else(|| Error::invalid(format!("page {} has panels 1 to {n}, not {k}", p.page)));
    // every panel with its old number
    let mut v: Vec<(Option<usize>, Drawn)> = t.pages[i].panels.iter().cloned().enumerate().map(|(k, d)| (Some(k), d)).collect();
    let loose: Vec<manga::Bubble> = v.iter().flat_map(|d| d.1.panel.bubbles.clone()).collect();
    let structure = p.remove.is_some() || p.merge.is_some() || p.split.is_some() || p.add.is_some() || p.panels.is_some() || p.double.is_some();
    if !structure && p.order.is_none() { return Err(Error::invalid("nothing to do: give order, merge, split, add, remove, panels or double")) }
    let mut sort = structure;
    let new = |c: Vec<[f32; 2]>| (None, Drawn { panel: Panel { corners: c, border: Border::Framed, bubbles: vec![] }, read: None });
    if let Some(d) = p.double {
        let page = manga::read(&load(s, &t.pages[i].file)?, t.direction, Some(d));
        t.pages[i].double = d;
        v = page.panels.into_iter().map(|panel| (None, Drawn { panel, read: None })).collect();
    }
    if let Some(all) = &p.panels {
        if p.double.is_some() || p.merge.is_some() || p.split.is_some() || p.add.is_some() || p.remove.is_some() || p.order.is_some() { return Err(Error::invalid("`panels` gives all panels of the page in their order; nothing else goes with it")) }
        // one that lies where one was keeps its number and what was read
        let old = std::mem::take(&mut v);
        for o in all {
            let c = o.corners()?;
            let r = manga::bounds(&c);
            let same = |q: &Panel| { let a = q.area(); let both = (a[2].min(r[2]) - a[0].max(r[0])).max(0.0) * (a[3].min(r[3]) - a[1].max(r[1])).max(0.0); both / ((a[2] - a[0]) * (a[3] - a[1]) + (r[2] - r[0]) * (r[3] - r[1]) - both).max(1e-6) };
            let near = old.iter().filter(|o| v.iter().all(|w| w.0 != o.0)).max_by(|a, b| same(&a.1.panel).total_cmp(&same(&b.1.panel))).filter(|o| same(&o.1.panel) > 0.5);
            v.push(match near { Some((k, d)) => (*k, Drawn { panel: Panel { corners: c, ..d.panel.clone() }, read: d.read.clone() }), None => new(c) });
        }
        sort = false;
    }
    for g in p.merge.iter().flatten() {
        let g = g.iter().map(|k| good(*k)).collect::<Result<IndexSet<_>>>()?;
        if g.len() < 2 { return Err(Error::invalid("merge takes groups of panels that are one: [[2, 3]]")) }
        let mut corners = vec![];
        let mut read: Option<Reading> = None;
        for (k, d) in v.iter().filter(|x| x.0.is_some_and(|k| g.contains(&k))) {
            _ = k;
            corners.extend(d.panel.corners.clone());
            if let Some(r) = &d.read { read = Some(match read { None => r.clone(), Some(mut a) => { a.says.extend(r.says.clone()); a.does.extend(r.does.clone()); a } }) }
        }
        if corners.is_empty() { return Err(Error::invalid("these panels are gone already")) }
        let b = manga::bounds(&corners);
        let border = v.iter().find(|x| x.0 == Some(g[0])).map_or(Border::Framed, |x| x.1.panel.border);
        v.retain(|x| x.0.is_none_or(|k| !g.contains(&k)));
        v.push((Some(g[0]), Drawn { panel: Panel { corners: vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]], border, bubbles: vec![] }, read }));
    }
    for x in p.split.iter().flatten() {
        let k = good(x.panel)?;
        let at = v.iter().position(|y| y.0 == Some(k)).ok_or_else(|| Error::invalid(format!("panel {} is gone already", x.panel)))?;
        let (a, b) = (x.at.unwrap_or(0.5), x.to.or(x.at).unwrap_or(0.5));
        if !(0.02..=0.98).contains(&a) || !(0.02..=0.98).contains(&b) { return Err(Error::invalid(format!("the cut lies between 0 and 1 of the panel, not at {a}"))) }
        let d = v[at].1.clone();
        let r = d.panel.area();
        let (w, h) = (r[2] - r[0], r[3] - r[1]);
        let line = if x.into == Into_::Columns { [[r[0] + a * w, r[1]], [r[0] + b * w, r[3]]] } else { [[r[0], r[1] + a * h], [r[2], r[1] + b * h]] };
        let half = |sign: f32| Drawn { panel: Panel { corners: half_of(&d.panel.corners, line, sign), ..d.panel.clone() }, read: d.read.clone().filter(|_| sign < 0.0) };
        let (one, two) = (half(-1.0), half(1.0));
        if one.panel.corners.len() < 3 || two.panel.corners.len() < 3 { return Err(Error::invalid("this cut does not go through the panel")) }
        v[at] = (Some(k), one);
        v.push((None, two));
        if d.read.is_some() { s.note(format!("what was read in panel {} stays with one half; read both again", x.panel)) }
    }
    for k in p.remove.iter().flatten() { let k = good(*k)?; v.retain(|x| x.0 != Some(k)) }
    for o in p.add.iter().flatten() { v.push(new(o.corners()?)) }
    if let Some(o) = &p.order {
        let o = o.iter().map(|k| good(*k)).collect::<Result<Vec<_>>>()?;
        let missing: Vec<String> = v.iter().filter_map(|x| x.0).filter(|k| !o.contains(k)).map(|k| (k + 1).to_string()).collect();
        if !missing.is_empty() { return Err(Error::invalid(format!("`order` has to name every panel once; {} is missing. `remove` takes one away", missing.join(", ")))) }
        if v.iter().any(|x| x.0.is_none()) { return Err(Error::invalid("new panels have no number yet: call manga.fix once for them, look at the page, then give the order")) }
        v.sort_by_key(|x| o.iter().position(|k| Some(*k) == x.0));
        sort = false;
    }
    // bubbles to the panels, everything into its order
    let mut page = Page { panels: v.iter().map(|x| Panel { bubbles: vec![], ..x.1.panel.clone() }).collect(), double: t.pages[i].double, paper: [1.0; 3] };
    if p.double.is_none() && structure { page.assign(loose) } else { for (q, x) in page.panels.iter_mut().zip(&v) { q.bubbles = x.1.panel.bubbles.clone() } }
    let before = page.panels.clone();
    page.sort(t.direction);
    if !sort { page.panels = before.iter().map(|b| page.panels.iter().find(|q| q.corners == b.corners).cloned().unwrap_or_else(|| b.clone())).collect() }
    let mut now = vec![];
    let mut new_number: Vec<Option<usize>> = vec![None; n];
    let mut used = vec![false; v.len()];
    for (at, q) in page.panels.into_iter().enumerate() {
        let from = v.iter().enumerate().position(|(j, x)| !used[j] && x.1.panel.corners == q.corners);
        if let Some(j) = from { used[j] = true; if let Some(k) = v[j].0 { new_number[k] = Some(at) } }
        now.push(Drawn { panel: q, read: from.and_then(|j| v[j].1.read.clone()) });
    }
    t.pages[i].panels = now;
    // numbers in the script
    let mut lost = IndexSet::new();
    for x in &mut t.scenes {
        for l in &mut x.script {
            for k in (0..n).rev() {
                let old = format!("\"{}\"", id(i, k));
                if !l.contains(&old) { continue }
                match new_number[k] { Some(m) => *l = l.replace(&old, &format!("\"#{}\"", id(i, m))), None => { lost.insert(id(i, k)); } }
            }
            *l = l.replace("\"#p", "\"p");
        }
    }
    if !lost.is_empty() { s.note(format!("the script still names {}, which is gone", lost.iter().cloned().collect::<Vec<_>>().join(", "))) }
    put(s, &t)?;
    let img = marked(s, &t, i, 1500, true)?;
    let file = save(s, &img, &format!("{}look/page_{}.jpg", t.folder, p.page))?;
    let changed: Vec<String> = new_number.iter().enumerate().filter(|(k, m)| **m != Some(*k)).map(|(k, m)| format!("{} is {}", k + 1, m.map_or("gone".into(), |m| (m + 1).to_string()))).collect();
    Ok(json!({ "page": counts(&t, 0)[i], "changed": changed, "pictures": [file] }))
}
/// The part of a shape on one side of a line.
fn half_of(p: &[[f32; 2]], [a, b]: [[f32; 2]; 2], sign: f32) -> Vec<[f32; 2]> {
    // sideways: left of a line that goes down, above one that goes right, is negative
    let steep = (b[1] - a[1]).abs() > (b[0] - a[0]).abs();
    let side = |q: [f32; 2]| { let c = (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]); sign * if steep { -c } else { c } };
    let mut out = vec![];
    for i in 0..p.len() {
        let (q, r) = (p[i], p[(i + 1) % p.len()]);
        let (x, y) = (side(q), side(r));
        if x >= 0.0 { out.push(q) }
        if (x > 0.0) != (y > 0.0) && (x - y).abs() > 1e-9 { let k = x / (x - y); out.push([q[0] + (r[0] - q[0]) * k, q[1] + (r[1] - q[1]) * k]) }
    }
    out.dedup_by(|a, b| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 1e-5);
    out
}

/// Write down what is in panels, after looking at them: who is seen and where, what is said word for word, what happens. manga.script makes the film script out of it, story.check compares it with the film.
///
/// `{"panels": {"p1.1": {"place": "Station", "who": {"Mira": [0.2, 0.1, 0.7, 1]}, "size": "medium", "does": ["Mira runs to Ken"], "says": [{"who": "Mira", "how": "callOut", "text": "Wait!"}], "effect": "speed_lines"}, "p1.2": {"skip": "title"}}}`
/// A panel that was read already is replaced; `null` forgets it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Read {
    #[schemars(with = "std::collections::BTreeMap<String, Option<Reading>>")]
    panels: IndexMap<String, Option<Reading>>,
}
/// Ways to speak that are no feelings.
const WAYS: [&str; 9] = ["whispering", "shouting", "off", "thought", "loud", "quietly", "yelling", "mumbling", "narration"];
fn read(s: &mut Session, p: Read) -> Result<Value> {
    let mut t = pages(s)?;
    if p.panels.is_empty() { return Err(Error::invalid("`panels` is empty: {\"p1.1\": {\"who\": [\"Mira\"], \"says\": [...]}}")) }
    let mut wrong: Vec<String> = vec![];
    let mut fresh = IndexSet::new();
    for (k, r) in p.panels {
        let (i, j) = t.panel(&k)?;
        if let Some(r) = &r {
            let mut bad = |e: Error| wrong.push(format!("{k}: {e}"));
            if let Some(z) = &r.size && let Err(e) = Size::parse(z) { bad(e) }
            if let Some(a) = &r.angle { for a in a.split(',').map(str::trim) {
                let known = Angle::parse(a).is_ok() || ["front", "profile", "back", "three_quarter"].iter().any(|w| a.to_lowercase().replace([' ', '-'], "_").contains(w)) || ["over ", "through ", "left", "right"].iter().any(|w| a.to_lowercase().starts_with(w));
                if !known { bad(Error::not_found("angle", a, Angle::NAMES.map(|x| x.0).into_iter().chain(["front", "profile", "back", "over Name", "through Name's eyes"]))) }
            } }
            for b in &r.says {
                if b.text.trim().is_empty() || b.who.trim().is_empty() { bad(Error::invalid("every bubble in `says` needs who and text; a box of text is said by NARRATOR")) }
                for h in b.how.iter().flat_map(|h| h.split(',')).map(str::trim) {
                    if mood(h).is_none() && !WAYS.iter().any(|w| h.to_lowercase().starts_with(w.trim_end_matches("ing"))) { bad(Error::not_found("feeling", h, genga_anime::act::MOODS.iter().map(|m| m.words[0]).chain(WAYS))) }
                }
            }
            for n in r.who.names() {
                if let Some(a) = r.who.area(&n) && !(a[0] < a[2] && a[1] < a[3] && a.iter().all(|v| (-0.3..=1.3).contains(v))) { bad(Error::invalid(format!("the box of {n} is [left, top, right, bottom] from 0 to 1 of the panel, not {a:?}"))) }
            }
            for n in r.who.names().into_iter().chain(r.says.iter().map(|b| b.who.clone())) { if !n.eq_ignore_ascii_case("narrator") && t.person(&n).is_none() { fresh.insert(n); } }
            let (found, said) = (t.pages[i].panels[j].panel.bubbles.len(), r.says.len());
            if r.skip.is_none() && said < found { s.note(format!("{}: {found} bubbles were found, {said} read; look again if one was missed", id(i, j))) }
        }
        t.pages[i].panels[j].read = r;
    }
    if !wrong.is_empty() { return Err(Error::invalid(format!("nothing was kept: {}", wrong.join("; ")))) }
    if !fresh.is_empty() { s.note(format!("not in the cast yet: {}; story.set {{\"cast\": {{...}}}} or character.like", fresh.iter().cloned().collect::<Vec<_>>().join(", "))) }
    put(s, &t)?;
    let all = t.pages.iter().map(|l| l.panels.len()).sum::<usize>();
    let open: Vec<String> = unread(&t);
    let mut out = json!({ "read": all - open.len(), "of": all });
    if !open.is_empty() { out["open"] = json!(open.iter().take(40).collect::<Vec<_>>()) } else { out["next"] = json!("manga.script makes the film script out of it") }
    Ok(out)
}
pub fn unread(t: &Story) -> Vec<String> {
    t.pages.iter().enumerate().flat_map(|(i, l)| l.panels.iter().enumerate().filter(|(_, d)| d.read.is_none()).map(move |(k, _)| id(i, k))).collect()
}

/// Make the film script out of what was read in the panels: one shot per panel, framed like the drawing, in the printed order, with every line word for word. Large panels stay longer than small ones, a row of small ones without words becomes a quick montage. The scenes go into the story; change them there with story.set. Scenes that are there already stay as they are, unless `again` is true.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MakeScript {
    /// only these pages, first and last
    pages: Option<[usize; 2]>,
    /// replace scenes of the same name
    #[serde(default)]
    again: bool,
}
fn script(s: &mut Session, p: MakeScript) -> Result<Value> {
    let mut t = pages(s)?;
    let [a, b] = p.pages.unwrap_or([1, t.pages.len()]);
    let (a, b) = (nth(&t, a)?, nth(&t, b)?);
    let open: Vec<String> = unread(&t).into_iter().filter(|x| t.panel(x).is_ok_and(|x| x.0 >= a && x.0 <= b)).collect();
    if !open.is_empty() { return Err(Error::invalid(format!("not read yet: {}. manga.panel shows them, manga.read keeps what is in them; a panel that is left out gets {{\"skip\": \"why\"}}", open.join(", ")))) }
    let made = draft(s, &t, a, b)?;
    if made.is_empty() { return Err(Error::invalid("every panel of these pages is left out")) }
    let mut out = vec![];
    for x in made {
        match t.scenes.iter().position(|y| y.name.eq_ignore_ascii_case(&x.name)) {
            Some(i) if p.again => t.scenes[i] = x.clone(),
            Some(_) => { out.push(json!({ "scene": x.name, "kept": "it was there already; \"again\": true replaces it" })); continue }
            None => t.scenes.push(x.clone()),
        }
        out.push(json!({ "scene": x.name, "place": x.place, "script": x.script }));
    }
    put(s, &t)?;
    Ok(json!({ "scenes": out, "next": "read it as a viewer: where does everybody stand (`Mira at [-2, 0] facing Ken` at the beginning of a scene), is every movement there? story.set changes scenes, story.check tells what is open" }))
}
/// What an ordinary shot of a panel looks like, before the script is written.
struct Cut { shot: String, lines: Vec<String>, seconds: f32, quick: bool }
fn draft(s: &mut Session, t: &Story, a: usize, b: usize) -> Result<Vec<SceneText>> {
    let frame = t.size[0] as f32 / t.size[1].max(1) as f32;
    let mut out: Vec<(SceneText, Vec<Cut>)> = vec![];
    let mut place = String::new();
    for i in a..=b {
        let (pw, ph) = image::image_dimensions(s.doc.resolve_path(&t.pages[i].file)).unwrap_or((1000, 1414));
        // a page of a webtoon is as long as it likes: count in screens
        let page = if t.direction == Direction::Webtoon { ph as f32 / (pw as f32 * 1.4) } else if t.pages[i].double { 2.0 } else { 1.0 };
        for (k, d) in t.pages[i].panels.iter().enumerate() {
            let Some(r) = d.read.as_ref().filter(|r| r.skip.is_none()) else { continue };
            let moved = r.place.as_ref().is_some_and(|p| !p.eq_ignore_ascii_case(&place));
            if let Some(p) = &r.place { place = p.clone() }
            if out.is_empty() || r.scene.is_some() || moved {
                let base = r.scene.clone().unwrap_or_else(|| if place.is_empty() { format!("Scene {}", out.len() + 1) } else { place.clone() });
                let name = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base} {n}") }).find(|n| !out.iter().any(|o| o.0.name.eq_ignore_ascii_case(n))).unwrap();
                out.push((SceneText { name, place: place.clone(), script: vec![] }, vec![]));
            }
            let last = out.last_mut().unwrap();
            last.0.script.extend(r.starts.iter().cloned());
            let box_ = d.panel.area();
            let shape = (box_[2] - box_[0]) * pw as f32 / ((box_[3] - box_[1]) * ph as f32).max(1.0);
            last.1.push(cut(t, r, &id(i, k), d.panel.size() * page, shape, frame));
        }
    }
    Ok(out.into_iter().map(|(mut x, mut cuts)| {
        // three small ones in a row without words
        let mut i = 0;
        while i < cuts.len() {
            let n = cuts[i..].iter().take_while(|c| c.quick).count();
            if n >= 3 { for (j, c) in cuts[i..i + n].iter_mut().enumerate() { c.seconds = if j + 1 == n { 1.2 } else { 0.8 } } }
            i += n.max(1);
        }
        for c in cuts {
            x.script.push(c.shot.replace("@", &format!("{:.1}s", c.seconds)));
            if c.lines.iter().all(|l| l.starts_with('&')) { x.script.push(format!("WAIT {:.1}", c.seconds)) }
            // a line that begins together with "the one before" needs one
            let (with, first): (Vec<_>, Vec<_>) = c.lines.into_iter().partition(|l| l.starts_with("& EFFECT") || l.starts_with("& SOUND"));
            x.script.extend(with);
            x.script.extend(first);
        }
        x
    }).collect())
}
fn cut(t: &Story, r: &Reading, panel: &str, area: f32, shape: f32, frame: f32) -> Cut {
    let name = |n: &str| t.person(n).cloned().unwrap_or_else(|| n.to_string());
    let who: Vec<String> = r.who.names().iter().map(|n| name(n)).collect();
    let note = json!({ "ref": panel });
    let mut lines: Vec<String> = vec![];
    if let Some(e) = &r.effect { lines.push(format!("& EFFECT {e}{}", if e.contains("lines") || e.contains("blur") { " 1s" } else { "" })) }
    if let Some(e) = &r.sound { lines.push(format!("& SOUND {e}")) }
    lines.extend(r.does.iter().cloned());
    for b in &r.says {
        let teller = b.who.eq_ignore_ascii_case("narrator");
        let mut how: Vec<String> = b.how.iter().flat_map(|h| h.split(',')).map(|h| h.trim()).filter(|h| !h.is_empty() && *h != "narration").map(|h| if h == "thought" { "off".into() } else { h.to_string() }).collect();
        if let Some(x) = b.to.as_ref().filter(|x| !x.eq_ignore_ascii_case(&b.who)) { how.push(format!("to {}", name(x))) }
        // who speaks from outside the panel is heard, not seen
        if !teller && !who.is_empty() && !who.contains(&name(&b.who)) && !how.iter().any(|h| h == "off") && b.how.as_deref() == Some("off") { how.push("off".into()) }
        let how = if how.is_empty() { String::new() } else { format!(" ({})", how.join(", ")) };
        lines.push(format!("{}{how}: {} {note}", if teller { "NARRATOR".into() } else { name(&b.who) }, b.text.split_whitespace().collect::<Vec<_>>().join(" ")));
    }
    let quiet = r.says.is_empty() && r.does.is_empty();
    let seconds = r.seconds.unwrap_or_else(|| (0.7 + 6.0 * area).clamp(0.9, 4.5)).max(0.3);
    let main = who.first();
    let area_of = main.and_then(|n| r.who.area(n).or_else(|| r.who.area(&r.who.names()[0])));
    let size = r.size.as_ref().and_then(|z| Size::parse(z).ok()).unwrap_or_else(|| match (area_of, main) { (Some(b), _) => size_of(b, shape), (None, Some(_)) => if who.len() > 1 { Size::MediumWide } else { Size::Medium }, _ => Size::Wide });
    let mut shot = format!("SHOT {}", size.name());
    let people = if who.len() > 1 && area_of.is_none() { who[..who.len().min(3)].join(" and ") } else { main.cloned().unwrap_or_default() };
    if !people.is_empty() { shot += &format!(" of {people}") }
    if let Some(a) = &r.angle { shot += &format!(", {a}") }
    if let Some(b) = area_of { let q = framed(b, shape, frame); shot += &format!(", box {} {} {} {}", q[0], q[1], q[2], q[3]) }
    else if quiet && area > 0.3 { shot += ", push in" }
    Cut { shot: format!("{shot}, @ {note}"), lines, seconds, quick: quiet && area < 0.12 && r.seconds.is_none() }
}
/// A box in a panel, as it lies in a film picture that shows the whole panel.
fn framed(b: [f32; 4], shape: f32, frame: f32) -> [f32; 4] {
    let (kx, ky) = if shape < frame { (shape / frame, 1.0) } else { (1.0, frame / shape) };
    let to = |v: f32, k: f32| (((0.5 + (v - 0.5) * k) * 100.0).round() / 100.0).clamp(-0.2, 1.2);
    [to(b[0], kx), to(b[1], ky), to(b[2], kx), to(b[3], ky)]
}
/// How much of somebody a panel shows, guessed from the shape of the visible part.
fn size_of(b: [f32; 4], shape: f32) -> Size {
    let (w, h) = ((b[2] - b[0]) * shape, (b[3] - b[1]).max(0.01));
    if b[3] < 0.95 { return if h < 0.35 { Size::ExtremeWide } else { Size::Wide } }
    match w / h { r if r > 1.25 => Size::CloseUp, r if r > 0.85 => Size::MediumClose, r if r > 0.55 => Size::Medium, r if r > 0.4 => Size::MediumWide, _ => Size::Wide }
}

pub(super) fn register(r: &mut Registry) {
    r.op("manga.open", open);
    r.op("manga.page", show_page).read_only();
    r.op("manga.panel", show_panel).read_only();
    r.op("manga.fix", fix);
    r.op("manga.read", read);
    r.op("manga.script", script);
}
