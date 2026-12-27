//! One person followed through a film.

use crate::{Marks, People, Rect, at, track::*};
use image::RgbImage;
use genga_core::*;
use serde::{Deserialize, Serialize};

/// Whom to follow.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Who {
    /// the largest and clearest person
    #[default]
    Best,
    /// counted from the left in the first picture with people, from 1
    Number(usize),
    /// a place in the first picture, 0..1 from its top left corner
    At(Vec2),
}

/// What was seen in one picture.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Seen {
    /// the 133 points; empty when the person was not found
    pub marks: Marks,
    /// metres behind the middle of the hips, for each point
    pub depth: Vec<f32>,
    /// 21 points of the left and the right hand
    pub hands: [Marks; 2],
    /// 106 points
    pub face: Marks,
    /// the picture against which the background was compared
    pub base: usize,
    /// places of the background there and here
    pub still: Vec<(Vec2, Vec2)>,
}

/// A film as the networks saw it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Clip {
    pub size: [u32; 2],
    pub fps: f32,
    pub frames: Vec<Seen>,
    /// boxes of everybody in the first picture with people, from left to right
    pub people: Vec<Rect>,
    /// which of them was followed
    pub followed: usize,
    /// the picture where they were counted
    pub first: usize,
    /// here the film cuts to another shot; the rest was not used
    pub cut: Option<usize>,
}

/// Look at `count` pictures and follow a person. `hands` and `face` cost a little time each.
pub fn watch(count: usize, fps: f32, who: Who, people: &People, parts: bool, picture: &mut dyn FnMut(usize) -> Result<RgbImage>, progress: &mut dyn FnMut(usize) -> Result<()>) -> Result<Clip> {
    let mut clip = Clip { fps, ..Default::default() };
    let mut last: Option<Rect> = None;
    let mut speed = Vec2::ZERO;
    let mut before: Option<Levels> = None;
    // the background: a picture, its places, where they are now
    let mut base: Option<(usize, Levels, Vec<Vec2>, Vec<Option<Vec2>>)> = None;
    let mut lost = 0;
    for i in 0..count {
        progress(i)?;
        let img = picture(i)?;
        clip.size = [img.width(), img.height()];
        let size = vec2(img.width() as f32, img.height() as f32);
        let levels = Levels::new(&img);
        let mut seen = Seen { base: i, ..Default::default() };
        let mut again = base.is_none();
        if let Some((b, from, places, now)) = &mut base {
            let start = places.len().max(1);
            let next: Vec<Option<Vec2>> = places.iter().zip(&*now).map(|(p, g)| from.follow(&levels, *p, (*g)?)).collect();
            let found = next.iter().flatten().count();
            if before.as_ref().is_some_and(|b| b.differs(&levels) > 0.12) && found * 5 < start {
                clip.cut = Some(i);
                break;
            }
            seen.base = *b;
            seen.still = places.iter().zip(&next).filter_map(|(p, n)| Some((*p, (*n)?))).collect();
            again = found * 2 < start;
            *now = next;
        }
        before = Some(levels.clone());

        // where is the person? the box from the last picture moves on; look for it anew now and then
        let guess = last.map(|r| Rect { min: r.min + speed, max: r.max + speed });
        let mut rect = guess;
        let mut everybody = vec![];
        if guess.is_none() || i % 12 == 0 || lost > 0 || again {
            everybody = people.find(&img)?;
            let mut boxes: Vec<Rect> = everybody.iter().filter(|b| b.1 > 0.4).map(|b| b.0).collect();
            if clip.people.is_empty() && !boxes.is_empty() {
                let mut order: Vec<usize> = (0..boxes.len()).collect();
                order.sort_by(|a, b| boxes[*a].center().x.total_cmp(&boxes[*b].center().x));
                let score = |b: usize| boxes[b].area() * everybody[b].1 / (1.0 + (boxes[b].center() / size - 0.5).length());
                let pick = match who {
                    Who::Best => order.iter().position(|b| (0..boxes.len()).all(|c| score(*b) >= score(c))).unwrap_or(0),
                    Who::Number(n) if (1..=boxes.len()).contains(&n) => n - 1,
                    Who::Number(n) => return Err(Error::invalid(format!("`person` {n}: there {} in the first picture; give a number from 1 (left) to {}", if boxes.len() == 1 { "is one person".into() } else { format!("are {} people", boxes.len()) }, boxes.len()))),
                    Who::At(p) => (0..order.len()).min_by(|a, b| {
                        let off = |i: usize| { let r = &boxes[order[i]]; (r.min - p * size).max(p * size - r.max).max(Vec2::ZERO).length() * 10.0 + r.center().distance(p * size) };
                        off(*a).total_cmp(&off(*b))
                    }).unwrap_or(0),
                };
                clip.people = order.iter().map(|b| boxes[*b]).collect();
                (clip.followed, clip.first) = (pick, i);
                rect = Some(clip.people[pick]);
            } else if let Some(g) = guess {
                boxes.sort_by(|a, b| b.overlap(&g).total_cmp(&a.overlap(&g)));
                let near = |b: &Rect| b.overlap(&g) > 0.25 || lost > 0 && b.center().distance(g.center()) < g.size().y * (0.3 + 0.1 * lost as f32) && (0.4..2.5).contains(&(b.size().y / g.size().y.max(1.0)));
                match boxes.iter().find(|b| near(b)) {
                    Some(b) => rect = Some(*b),
                    None if lost > 0 => rect = None,
                    None => {}
                }
            }
        }
        if let Some(r) = rect {
            // depth and fingers change slowly: each is looked at in every second picture
            let deep = i % 2 == 0 || clip.frames.last().is_none_or(|f| f.depth.is_empty());
            let (m, d) = rayon::join(|| people.look(&img, &r), || if deep { people.lift(&img, &r).map(|d| d.0) } else { Ok(vec![]) });
            let (m, d) = (m?, d?);
            if m.sure() > 0.25 && m.rect(0.3).area() > 0.0 {
                let body = m.rect(0.3);
                let pad = body.size() * 0.04;
                let new = Rect { min: body.min - pad, max: body.max + pad };
                speed = last.map_or(Vec2::ZERO, |l| (new.center() - l.center()) * 0.7).clamp_length_max(0.2 * body.size().y);
                last = Some(new);
                lost = 0;
                if parts {
                    let [a, b] = std::array::from_fn(|s| if i % 2 == 1 { hand_rect(&m, s) } else { None });
                    let look = |r: Option<(Rect, f32)>| r.map_or(Ok(Marks::default()), |(r, t)| people.hand(&img, &r, t));
                    let ((a, b), f) = rayon::join(|| (look(a), look(b)), || face_rect(&m).map_or(Ok(Marks::default()), |(r, t)| people.face(&img, &r, t)));
                    seen.hands = [a?, b?];
                    seen.face = f?;
                }
                seen.marks = m;
                seen.depth = d;
            } else {
                lost += 1;
                speed = Vec2::ZERO;
            }
        } else {
            lost += 1;
        }
        if again {
            let mut avoid: Vec<Rect> = everybody.iter().map(|b| b.0).chain(last).collect();
            avoid.iter_mut().for_each(|r| { let pad = r.size() * 0.08; *r = Rect { min: r.min - pad, max: r.max + pad } });
            let places = levels.corners(&avoid);
            let now = places.iter().map(|p| Some(*p)).collect();
            base = Some((i, levels, places, now));
        }
        clip.frames.push(seen);
    }
    for i in 1..clip.frames.len() {
        if clip.frames[i].depth.is_empty() && !clip.frames[i].marks.at.is_empty() {
            let a = clip.frames[i - 1].depth.clone();
            let b = clip.frames.get(i + 1).map_or(&a, |f| if f.depth.is_empty() { &a } else { &f.depth });
            clip.frames[i].depth = a.iter().zip(b).map(|(a, b)| (a + b) / 2.0).collect();
        }
    }
    Ok(clip)
}

/// The square around a hand and which way it points (clockwise from up), from the points of the body.
fn hand_rect(m: &Marks, side: usize) -> Option<(Rect, f32)> {
    let (e, w) = (at::ELBOW[side], at::WRIST[side]);
    if m.score[w] < 0.3 {
        return None;
    }
    let (elbow, wrist) = (m.at[e], m.at[w]);
    // a hand is as long as the face is high and three quarters of the forearm
    let long = |a: usize, b: usize| if m.score[a].min(m.score[b]) > 0.3 { m.at[a].distance(m.at[b]) } else { 0.0 };
    let trunk = long(at::SHOULDER[0], at::HIP[0]).max(long(at::SHOULDER[1], at::HIP[1]));
    let len = (long(e, w) * 0.75).max(trunk * 0.38);
    if len < 12.0 {
        return None;
    }
    let k = at::HAND[side];
    let sure = m.mean_score(k..k + 21) > 0.3;
    let tip = if sure { m.at[k + 9] } else { wrist + (wrist - elbow).normalize_or(Vec2::Y) * len * 0.5 };
    let dir = (tip - wrist).normalize_or(Vec2::Y);
    let center = if sure { Rect::around(m.at[k..k + 21].iter().zip(&m.score[k..k + 21]).filter(|p| *p.1 > 0.25).map(|p| *p.0)).center() } else { wrist + dir * len * 0.45 };
    let r = Vec2::splat(len * 0.6);
    Some((Rect { min: center - r, max: center + r }, dir.x.atan2(-dir.y)))
}
/// The box of a face and its tilt.
fn face_rect(m: &Marks) -> Option<(Rect, f32)> {
    let f = at::FACE..at::FACE + 68;
    if m.mean_score(f.clone()) < 0.3 {
        return None;
    }
    let r = Rect::around(m.at[f].iter().copied());
    let eyes = m.at[at::EYE[0]] - m.at[at::EYE[1]];
    // a face from behind or a tiny one says nothing
    (r.size().y > 24.0).then(|| (r, if eyes.length() > 3.0 { eyes.y.atan2(eyes.x) } else { 0.0 }))
}

impl Clip {
    /// How the camera is turned in each picture against the first one, and whether it moves at all.
    /// `focal` in pixels.
    pub fn turns(&self, focal: f32) -> (Vec<Quat>, bool) {
        let mid = vec2(self.size[0] as f32, self.size[1] as f32) / 2.0;
        let ray = |p: Vec2| (p - mid).extend(focal).normalize();
        let mut out: Vec<Quat> = vec![];
        for (i, f) in self.frames.iter().enumerate() {
            let last = out.last().copied().unwrap_or_default();
            let start = out.get(f.base).copied().unwrap_or(last);
            let pairs: Vec<_> = f.still.iter().map(|(a, b)| (ray(*b), ray(*a))).collect();
            let q = if f.base == i { Some(Quat::IDENTITY) } else { turn_between(&pairs, 3.0 / focal).filter(|(_, n)| *n >= 8 && n * 3 > pairs.len()).map(|q| q.0) };
            // a new base is taken in the same picture whose turn was just found from the old one
            out.push(q.map_or(last, |q| (start * q).normalize()));
        }
        let most = out.iter().map(|q| q.angle_between(Quat::IDENTITY)).fold(0.0, f32::max);
        // less than 1 % of the picture: a tripod
        if most * focal < 0.012 * self.size[0].max(self.size[1]) as f32 { (vec![Quat::IDENTITY; out.len()], false) } else { (out, true) }
    }
}
