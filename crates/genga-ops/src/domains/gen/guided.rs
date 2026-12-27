//! gen.motion with a guide: the movement of a shot, drawn.

use super::{drawing::{Move, Place, Redo, film_out, output}, *};
use image::{RgbImage, imageops::FilterType};
use genga_gen::follow::{self, Drawn, Piece, Shot as Guide};
use std::collections::BTreeMap;

/// What only makes sense without a guide, and the other way round.
pub(super) fn check(p: &Move) -> Result<()> {
    let with = |list: &[(&str, bool)]| list.iter().filter(|x| x.1).map(|x| format!("\"{}\"", x.0)).collect::<Vec<_>>().join(", ");
    if p.guide.is_some() {
        let wrong = with(&[("from", p.from.is_some()), ("to", p.to.is_some()), ("seconds", p.seconds.is_some()), ("trim_start", p.trim_start)]);
        if !wrong.is_empty() {
            return Err(Error::invalid(format!("{wrong} cannot be used with \"guide\": the shot says what moves and how long. Painted pictures go into \"keys\": {{\"1\": \"runs.png\", \"25\": \"bent.png\"}}, a part of the shot is \"first\" and \"last\"")));
        }
    } else {
        let wrong = with(&[("keys", !p.keys.is_empty()), ("place", p.place.is_some()), ("hold", p.hold.is_some()), ("repeat", p.repeat.is_some()), ("parts", p.parts.is_some()), ("redo", p.redo.is_some()), ("crisp", p.crisp.is_some()), ("first", p.first.is_some()), ("last", p.last.is_some())]);
        if !wrong.is_empty() {
            return Err(Error::invalid(format!("{wrong} belong to \"guide\", the folder that film.guides makes of a shot")));
        }
        if p.from.is_none() {
            return Err(Error::invalid("give \"guide\": the folder that film.guides makes of a shot, with painted \"keys\"; or \"from\": one painted picture whose face or cloth should move"));
        }
    }
    Ok(())
}
/// "3, 5 to 9"
fn runs(v: &[usize]) -> String {
    let mut out: Vec<[usize; 2]> = vec![];
    for x in v {
        match out.last_mut() {
            Some(l) if l[1] + 1 == *x => l[1] = *x,
            _ => out.push([*x, *x]),
        }
    }
    out.iter().map(|[a, b]| if a == b { a.to_string() } else { format!("{a} to {b}") }).collect::<Vec<_>>().join(", ")
}
/// Painted pictures by number, or by the name that film.guides gave them, in order.
fn numbered(shot: &Guide, list: &BTreeMap<String, String>) -> Result<Vec<(usize, String)>> {
    let mut out: Vec<(usize, String)> = vec![];
    for (k, f) in list {
        let n = match k.trim().parse::<usize>() {
            Ok(n) => n,
            Err(_) => shot.keys.iter().find(|x| x.0 == *k).map(|x| x.1).ok_or_else(|| Error::not_found("key", k, shot.keys.iter().map(|x| &*x.0)))?,
        };
        if !(1..=shot.pictures).contains(&n) {
            return Err(Error::invalid(format!("there is no picture {n} for \"{f}\"; the guide has 1 to {}", shot.pictures)));
        }
        out.push((n, f.clone()));
    }
    out.sort();
    if let Some(w) = out.windows(2).find(|w| w[0].0 == w[1].0) {
        return Err(Error::invalid(format!("picture {} is painted twice: {} and {}", w[0].0, w[0].1, w[1].1)));
    }
    Ok(out)
}
pub(super) fn draw(s: &mut Session, p: Move, guide: &str) -> Result<Value> {
    let folder = match &p.place {
        Some(Place::Folder(f)) => {
            let f = s.doc.resolve_path(f);
            if f.is_file() {
                return Err(Error::invalid(format!("say which picture of the shot {} shows: \"place\": {{\"1\": \"...\"}}", f.display())));
            }
            Some(f)
        }
        _ => None,
    };
    let mut shot = Guide::open(&s.doc.resolve_path(guide), folder.as_deref())?;
    let (first, last) = (p.first.unwrap_or(1), p.last.unwrap_or(shot.pictures));
    if first < 1 || last > shot.pictures {
        return Err(Error::invalid(format!("the guide has pictures 1 to {}, not {first} to {last}", shot.pictures)));
    }
    let (hold, repeat) = (p.hold.unwrap_or_else(|| shot.hold()), p.repeat.unwrap_or(follow::REPEAT));
    let painted = numbered(&shot, &p.keys)?;
    if painted.is_empty() {
        let list = shot.keys.iter().map(|k| format!("{} (picture {})", k.0, k.1)).collect::<Vec<_>>().join(", ");
        return Err(Error::invalid(format!("\"keys\" is empty: the model needs painted pictures of this shot to know how the figure looks. Paint those in {}{} with gen.repaint, then give them by number: {{\"1\": \"runs.png\", \"25\": \"bent.png\"}}", shot.dir.join("keys").display(), if list.is_empty() { String::new() } else { format!(": {list}") })));
    }
    let numbers: Vec<usize> = painted.iter().map(|k| k.0).collect();
    let parts = {
        let all = follow::drawings(first, last, &numbers, hold)?;
        follow::pieces(&all, &numbers, repeat)?.iter().map(|(a, b)| all[*a..=*b].to_vec()).collect::<Vec<_>>()
    };
    let w = p.width.unwrap_or(1664) / 2 * 2;
    let full = (w, shot.height(w));
    // a film has 24 pictures a second; a guide of very fast movement has more
    let every = ((shot.fps / 24.0).round() as usize).clamp(1, hold as usize);
    let (mut count, fps) = ((last - first) / every + 1, shot.fps / every as f32);
    if p.parts == Some(0) {
        return Err(Error::invalid("\"parts\" is how many new parts are drawn now, at least 1"));
    }
    if fps < 23.0 {
        s.note(format!("the guide has {fps} pictures a second; film.guides with \"fps\": 24 lets the place slide more smoothly"));
    }
    let (path, target) = output(s, p.path.as_deref(), count)?;
    engine::ready(Pack::Guided)?;
    let read = |f: &str| -> Result<RgbImage> {
        let i = load(s, f)?;
        let (a, b) = (i.width() as f32 / i.height() as f32, full.0 as f32 / full.1 as f32);
        if (a / b - 1.0).abs() > 0.03 {
            return Err(Error::invalid(format!("{f} is {} x {}, but the pictures of the guide are {} x {}: paint over the picture of the guide as it is, without cropping", i.width(), i.height(), shot.size.0, shot.size.1)));
        }
        Ok(image::imageops::resize(&image::DynamicImage::ImageRgba8(i).to_rgb8(), full.0, full.1, FilterType::Lanczos3))
    };
    let keys = painted.iter().filter(|k| (first..=last).contains(&k.0)).map(|(n, f)| Ok((*n, read(f)?))).collect::<Result<Vec<_>>>()?;
    match &p.place {
        None => s.note(format!("the place is the render from the guide; for the look of a painted film paint {} too (gen.repaint, without people) and give it in \"place\": {{\"1\": \"...\"}}", shot.dir.join("place/0001.png").display())),
        Some(Place::Some(m)) => {
            let m = numbered(&shot, m)?;
            if m.is_empty() {
                return Err(Error::invalid("\"place\" is empty; give a painted picture by number, {\"1\": \"place1.png\"}, or leave it out"));
            }
            let m = m.iter().map(|(n, f)| Ok((*n, read(f)?))).collect::<Result<Vec<_>>>()?;
            shot.paint_place(m, (first, last))?;
        }
        Some(Place::Folder(_)) => {}
    }
    shot.check(first, last)?;
    free_card(s);
    let mut work = Work { shot, keys, prompt: p.prompt.trim().to_string(), repeat, full, crisp: p.crisp.unwrap_or(true), limit: p.parts.unwrap_or(usize::MAX), done: vec![], from: BTreeMap::new(), told: vec![], tiles: BTreeMap::new(), new: 0, seconds: 0.0, memory: 0, soft: vec![], bare: vec![] };
    let seed = p.seed.unwrap_or(7);
    let list = match &p.redo {
        None => vec![],
        Some(Redo::Drawings(v)) => v.iter().map(|n| (*n, seed + 1)).collect(),
        Some(Redo::Seeds(m)) => m.iter().map(|(n, seed)| Ok((n.trim().parse::<usize>().map_err(|_| Error::invalid(format!("\"redo\" has \"{n}\"; it needs the numbers of drawings: {{\"15\": 9}}")))?, *seed))).collect::<Result<Vec<_>>>()?,
    };
    let painted: Vec<(usize, u64)> = if p.keep_keys.unwrap_or(false) { vec![] } else { work.keys.iter().map(|k| (k.0, seed)).collect() };
    // the last part of the bar is for what is drawn again
    let more = (painted.len() * 3 + list.len() * 2).div_ceil(follow::longest(repeat));
    let bar = |i: usize| 0.92 * i as f32 / (parts.len() + more) as f32;
    let mut left = 0;
    for (i, part) in parts.iter().enumerate() {
        let name = if parts.len() > 1 { format!("part {} of {}", i + 1, parts.len()) } else { String::new() };
        if !work.draw(s, part, seed, None, &name, (bar(i), bar(i + 1)))? {
            // the card is free for others now; what there is becomes a clip
            left = parts.len() - i;
            count = (part[0] - first) / every + 1;
            break;
        }
    }
    let mut jumps = if left > 0 { vec![] } else { work.jumps()? };
    // the paintings gave the look; now the model draws these pictures too, or they flash up between its own
    let mut runs_of = vec![(work.again(&list, &parts)?, "drawing again")];
    if left == 0 && work.from.len() > painted.len() {
        runs_of.insert(0, (work.again(&painted, &parts)?, "drawing the keys like their neighbours"));
    }
    let all: usize = runs_of.iter().map(|r| r.0.len()).sum();
    let mut i = 0;
    for (run, name) in runs_of.iter().flat_map(|(r, name)| r.iter().map(move |r| (r, name))) {
        let at = |i: usize| bar(parts.len()) + (0.92 - bar(parts.len())) * i as f32 / all as f32;
        if !work.draw(s, &run.numbers, run.seed, Some(&run.new), name, (at(i), at(i + 1)))? {
            left += all - i;
            break;
        }
        i += 1;
    }
    // what was drawn again is no question any more, or not yet
    let new: Vec<u64> = work.told.iter().filter_map(|t| t["again"].as_array()).flatten().filter_map(Value::as_u64).collect();
    jumps.iter_mut().for_each(|(_, redo)| redo.retain(|n| !new.contains(&(*n as u64))));
    jumps.retain(|j| !j.1.is_empty() && left == 0);
    if left > 0 {
        work.soft.retain(|n| painted.iter().all(|k| k.0 != *n));
    }
    for (k, redo) in &jumps {
        s.note(format!("the film jumps at the painted key {k}: it differs from the drawing beside it much more than the scene moves, usually because the painting shows a finger, a fold or a light that the guide has not. \"redo\": {redo:?} draws what looks like it anew; or paint the key again over the picture of the guide"));
    }
    let Work { shot, done, from, told, tiles, soft, bare, seconds, memory, .. } = work;
    if !bare.is_empty() {
        s.note(format!("no painted key in drawings {}: they only go on from the drawing before, so hair, clothes and small things may change (the colours are held). Look at them; a key at the end of such a part holds them", bare.join(" and ")));
    }
    let drawn = tiles.len();
    if !soft.is_empty() {
        s.note(format!("drawing {} {} less crisp than the others: the figure moves far there. Look at them; draw them again with \"redo\": {soft:?}; or paint a key there{}", runs(&soft), if soft.len() == 1 { "is" } else { "are" }, if repeat < 4 { ", or use \"repeat\": 4" } else { "" }));
    }
    // what a program can give as "redo" in its next call
    let doubtful: std::collections::BTreeSet<usize> = soft.iter().filter(|_| left == 0).chain(jumps.iter().flat_map(|j| &j.1)).copied().collect();
    let nth = drawn.div_ceil(24);
    let shown: Vec<(String, RgbaImage)> = tiles.into_values().enumerate().filter(|(i, _)| i % nth == 0 || *i + 1 == drawn).map(|x| x.1).collect();
    let look = store(&sheet(&shown, 6), None, "motion-sheet")?;
    let mut cel: Option<(usize, follow::Cel)> = None;
    let names = film_out(s, target, &path, full, fps, count, 0.92, &mut |i| {
        let k = first + i * every;
        // all pictures of a held drawing come from the same piece
        let (_, &(j, i)) = from.range(..=k).next_back().unwrap_or_else(|| from.iter().next().unwrap());
        if cel.as_ref().is_none_or(|(at, c)| (*at, c.i) != (j, i)) {
            cel = Some((j, done[j].cel(&shot, i)?));
        }
        done[j].piece.lay(&shot, &cel.as_ref().unwrap().1, k)
    })?;
    let mut r = json!({
        "clip": path, "picture": look, "drawings": drawn, "pictures": count, "hold": super::super::num(hold), "repeat": repeat, "fps": fps, "length": super::super::num(count as f32 / fps), "size": [full.0, full.1],
        "parts": told, "soft": soft, "jumps": jumps.iter().map(|j| j.0).collect::<Vec<_>>(), "redo": doubtful, "seconds": seconds.round(), "graphics_memory_mb": memory,
    });
    if left > 0 {
        r["parts_left"] = json!(left);
        r["next"] = json!(format!("{left} of {} parts are not drawn yet; the same call goes on with them. Look at the drawings first", parts.len() + all));
    } else if names.is_empty() {
        r["next"] = json!(format!("look at every drawing on the sheet; bad ones are drawn again with \"redo\": [numbers]; then strip.add {{\"type\": \"movie\", \"path\": \"{}\"}}", path.display()));
    }
    Ok(r)
}

/// A painted key jumps when it differs so many times more from the drawing beside it than two drawings usually do
/// (measured on a real shot: a key with another thumb 1.9 times, good keys up to 1.5, the model's own drawings 1.3).
const JUMP: f32 = 1.6;

/// Drawings that are drawn again in one go, with their neighbours.
#[derive(Clone)]
struct Run {
    numbers: Vec<usize>,
    new: Vec<usize>,
    seed: u64,
}
/// The shot while it is drawn.
struct Work {
    shot: Guide,
    keys: Vec<(usize, RgbImage)>,
    prompt: String,
    repeat: usize,
    full: (u32, u32),
    crisp: bool,
    /// how many new parts may be drawn
    limit: usize,
    done: Vec<Drawn>,
    /// for every drawing of the film: its piece and its place there
    from: BTreeMap<usize, (usize, usize)>,
    told: Vec<Value>,
    tiles: BTreeMap<usize, (String, RgbaImage)>,
    new: usize,
    seconds: f32,
    memory: u64,
    soft: Vec<usize>,
    bare: Vec<String>,
}
impl Work {
    /// Drawing `n` of the film as a finished picture.
    fn finished(&self, n: usize) -> Result<RgbImage> {
        let (j, i) = self.from[&n];
        let d = &self.done[j];
        d.piece.lay(&self.shot, &d.cel(&self.shot, i)?, n)
    }
    /// Draw one part, or take what was drawn before. `again`: only these drawings are new, for the others
    /// there is something. Gives false when no more new parts are wanted now.
    fn draw(&mut self, s: &mut Session, part: &[usize], seed: u64, again: Option<&[usize]>, name: &str, (from, to): (f32, f32)) -> Result<bool> {
        let at = |f: f32| from + (to - from) * f;
        let (a, b) = (part[0], part[part.len() - 1]);
        let words = |w: &str| if name.is_empty() { w.to_string() } else { format!("Pictures {a} to {b}, {name}: {w}") };
        s.progress(at(0.0), &words("Reading the guide"))?;
        let new = |n: &usize| again.is_some_and(|l| l.contains(n));
        // what is drawn again goes between the drawings as they are now, not between the paintings
        let mut known: Vec<(usize, RgbImage)> = self.keys.iter().filter(|k| (a..=b).contains(&k.0) && again.is_none()).cloned().collect();
        let starts = if known.iter().any(|k| k.0 == a) { "painted key" } else if self.from.contains_key(&a) { "drawing before" } else { "nothing" };
        // without a painted key it goes on from the last drawing of the piece before
        for n in part {
            if self.from.contains_key(n) && !new(n) && known.iter().all(|k| k.0 != *n) {
                known.push((*n, self.finished(*n)?));
            }
        }
        let home = genga_gen::setup::home();
        let name = Piece::name(&self.shot, part, &known, &format!("{} {:?} {seed} {}", self.repeat, self.full, self.prompt))?;
        let before = Piece::kept(&home, &name);
        let kept = before.is_some();
        if !kept && self.new >= self.limit {
            return Ok(false);
        }
        if known.iter().all(|k| k.0 == a) && starts == "drawing before" && again.is_none() {
            self.bare.push(format!("{} to {b}", part[1]));
        }
        let (piece, drawings, mut took) = if let Some((piece, drawings)) = before {
            (piece, drawings, 0.0)
        } else {
            self.new += 1;
            let piece = std::cell::RefCell::new(None);
            let (drawings, cost) = engine::guided(
                &self.prompt,
                seed,
                &mut |f, what| s.progress(at(0.85 * f), &words(what)).is_ok(),
                |dir, load| {
                    let new = Piece::plan(&self.shot, part, self.repeat, self.full, load)?;
                    new.write(&self.shot, &known, dir)?;
                    let r = (new.size, new.pictures());
                    *piece.borrow_mut() = Some(new);
                    Ok(r)
                },
                |npy, cost| Ok((piece.borrow().as_ref().unwrap().read(npy)?, cost)),
            )?;
            let piece = piece.into_inner().unwrap();
            self.memory = self.memory.max(cost.memory);
            piece.keep(&drawings, &home, &name, &self.done.iter().map(|d| d.name.clone()).collect::<Vec<_>>())?;
            (piece, drawings, cost.seconds)
        };
        // drawings that the film has already come from the piece before
        let show: Vec<usize> = (0..part.len()).filter(|i| again.map_or(!self.from.contains_key(&part[*i]), |l| l.contains(&part[*i]))).collect();
        if self.crisp {
            let todo: Vec<usize> = show.iter().copied().filter(|i| !Drawn::crisp_file(&home, &name, *i).is_file()).collect();
            if !todo.is_empty() {
                let files: Vec<PathBuf> = todo.iter().map(|i| home.join("drawn").join(&name).join(format!("{i:04}.png"))).collect();
                let cost = engine::crisp(&files, &mut |f, what| s.progress(at(0.85 + 0.15 * f), &words(what)).is_ok(), &mut |k, made| {
                    let large = image::open(made).map_err(|e| Error::other(format!("{}: {e}", made.display())))?.to_rgb8();
                    let (to, half) = (Drawn::crisp_file(&home, &name, todo[k]), home.join("drawn").join(&name).join("half.png"));
                    piece.film(todo[k], &large).save(&half).map_err(|e| Error::other(format!("{}: {e}", half.display())))?;
                    std::fs::rename(&half, &to).map_err(|e| Error::io(&to, e))
                })?;
                took += cost.seconds;
                self.memory = self.memory.max(cost.memory);
            }
        }
        self.seconds += took;
        let measure = piece.crispness(&self.shot, &drawings)?;
        let size = piece.size;
        let d = Drawn::new(&self.shot, piece, &home, &name, self.crisp, &known)?;
        for i in show {
            let (n, soft) = (part[i], measure[i] < 0.6);
            self.soft.retain(|x| *x != n);
            if soft {
                self.soft.push(n);
                self.soft.sort();
            }
            let [x0, y0, x1, y1] = d.piece.windows[i];
            let p = d.picture(i)?;
            let p = image::imageops::crop_imm(&p, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image();
            let small = image::imageops::resize(&p, (p.width() as f32 * 300.0 / p.height() as f32) as u32, 300, FilterType::Triangle);
            let mark = if again.is_some() { " again" } else if self.keys.iter().any(|k| k.0 == n) { " key" } else { "" };
            self.tiles.insert(n, (format!("{n}{mark}{}", if soft { " soft" } else { "" }), image::DynamicImage::ImageRgb8(small).to_rgba8()));
            self.from.insert(n, (self.done.len(), i));
        }
        let mut t = json!({ "first": a, "last": b, "starts_from": starts, "window": [size.0, size.1], "seconds": took.round() });
        if kept {
            t["kept"] = json!(true);
        }
        if let Some(l) = again {
            t["again"] = json!(l);
            t["seed"] = json!(seed);
        }
        self.told.push(t);
        self.done.push(d);
        Ok(true)
    }
    /// Painted keys where the film jumps, each with all that looks like it: when it fits on one side, the drawings
    /// there took over its look, up to the next key.
    fn jumps(&self) -> Result<Vec<(usize, Vec<usize>)>> {
        let mut last: Option<(usize, RgbImage)> = None;
        let mut all: Vec<(usize, usize, (f32, f32))> = vec![];
        for (&n, &(j, i)) in &self.from {
            let i = self.done[j].picture(i)?;
            if let Some((m, l)) = &last {
                all.push((*m, n, self.shot.jump((*m, l), (n, &i))?));
            }
            last = Some((n, i));
        }
        let mut sorted: Vec<f32> = all.iter().map(|x| x.2.1).collect();
        sorted.sort_by(f32::total_cmp);
        let usual = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
        let jumps = |x: (f32, f32)| x.0 > 6.0 && x.1 > JUMP * usual;
        let key = |n: usize| self.keys.iter().any(|k| k.0 == n);
        let mut out = vec![];
        for k in self.keys.iter().map(|k| k.0) {
            let before = all.iter().any(|x| x.1 == k && jumps(x.2));
            let after = all.iter().any(|x| x.0 == k && jumps(x.2));
            let mut redo = vec![k];
            if before && !after {
                redo.extend(self.from.keys().copied().filter(|n| *n > k).take_while(|n| !key(*n)));
            }
            if after && !before {
                redo.extend(self.from.keys().rev().copied().filter(|n| *n < k).take_while(|n| !key(*n)));
                redo.sort();
            }
            if before || after {
                out.push((k, redo));
            }
        }
        Ok(out)
    }
    /// The runs that draw a list of drawings again, each between its neighbours.
    fn again(&self, list: &[(usize, u64)], parts: &[Vec<usize>]) -> Result<Vec<Run>> {
        let all: Vec<usize> = self.from.keys().copied().collect();
        let mut wanted: BTreeMap<usize, u64> = BTreeMap::new();
        for (n, seed) in list {
            // a held drawing is seen in several pictures
            let Some(i) = all.partition_point(|x| x <= n).checked_sub(1).filter(|_| *n <= *parts.last().unwrap().last().unwrap()) else {
                return Err(Error::invalid(format!("\"redo\": there is no drawing {n}; there are {}", runs(&parts.iter().flatten().copied().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>()))));
            };
            if parts.iter().flatten().any(|x| *x > all[i] && x <= n) {
                continue; // not drawn yet
            }
            wanted.insert(all[i], *seed);
        }
        let mut out: Vec<Run> = vec![];
        let mut i = 0;
        while i < all.len() {
            let Some(seed) = wanted.get(&all[i]).copied() else {
                i += 1;
                continue;
            };
            let e = (i..all.len()).take_while(|j| wanted.get(&all[*j]) == Some(&seed)).last().unwrap();
            let around = &all[i.saturating_sub(1)..=(e + 1).min(all.len() - 1)];
            let fixed: Vec<usize> = around.iter().copied().filter(|n| !(all[i]..=all[e]).contains(n)).collect();
            for (a, b) in follow::pieces(around, &fixed, self.repeat)? {
                let numbers = around[a..=b].to_vec();
                let new = numbers.iter().copied().filter(|n| !fixed.contains(n) && !out.iter().any(|r| r.new.contains(n))).collect();
                out.push(Run { numbers, new, seed });
            }
            i = e + 1;
        }
        // one run can draw at several places of the film
        let most = follow::longest(self.repeat);
        let pack = |size: usize| {
            let mut packed: Vec<Run> = vec![];
            for r in &out {
                if let Some(p) = packed.last_mut().filter(|p| p.seed == r.seed && !r.numbers.iter().any(|n| p.new.contains(n))) {
                    let mut both = [p.numbers.as_slice(), &r.numbers].concat();
                    both.sort();
                    both.dedup();
                    if both.len() <= size {
                        p.numbers = both;
                        p.new.extend(&r.new);
                        continue;
                    }
                }
                packed.push(r.clone());
            }
            packed
        };
        let fewest = pack(most).len();
        Ok((2..=most).map(pack).find(|p| p.len() == fewest).unwrap_or_default())
    }
}
