//! Windmills, propellers, fans: the part whose picture fits onto itself after a part of a turn.

use super::cut::*;
use super::*;
use genga_vision::views::Body;

struct Star {
    center: Vec2,
    /// pixels
    r: f32,
    arms: usize,
    /// depth where the blades end
    back: f32,
    sure: f32,
}

pub(super) fn rig(s: &mut Session, job: &Job) -> Result<Value> {
    fresh(s, job)?;
    let known = known(job, &["rotor"])?;
    let e = s.eval();
    let body = Body::of(&s.doc, &e, Some(&job.objects));
    let w = Whole::of(s, &job.objects)?;
    let size = w.bounds().size();
    // front, above, side: the first one that fits well
    let mut best: Option<(Side, Vec3, Star)> = None;
    for from in [Vec3::NEG_Y, Vec3::Z, Vec3::X, Vec3::NEG_X, Vec3::Y] {
        let v = Side::new(&body, from);
        let hint = known.get("rotor").map(|p| v.at(*p));
        if let Some(t) = star(&v, hint) && best.as_ref().is_none_or(|b| t.sure > b.2.sure + 0.08) {
            best = Some((v, from, t));
        }
    }
    let Some((v, from, t)) = best.filter(|b| b.2.sure > 0.35) else {
        return Err(Error::invalid("no part that turns is to be seen: nothing here has equal arms around a middle. Give the middle of the part in `points`: {\"rotor\": [x, y, z]}, or pass `kind` \"object\""));
    };
    let near = v.place(t.center.x, t.center.y, 0.0);
    let back = v.place(t.center.x, t.center.y, t.back);
    let look = Cover::of(s, job, &w, |f| (w.mesh.face_center(f) - back).length());
    let r = t.r * v.px;
    let front = near.lerp(back, 0.2);
    let cutter = drum(back, front, r * 1.02, &look);
    let hub = w.bvh.ray(near, -from, size.length() * 3.0).map_or(back, |h| h.position);
    let pivot = back.lerp(hub, 0.5);
    let axis = from.to_array().map(|x| x as f64);
    let piece = Piece { name: "rotor".into(), cutter, gap: None, core: None, extra: None, pivot, turn: Quat::IDENTITY, props: vec![("joint", json!("rotor")), ("axis", json!(axis)), ("radius", json!(num(r)))], most: 1.0 };
    let names = cut(s, job, vec![piece], None, Kind::Machine)?;
    let mut a = answer(s, job, &names, 0.5)?;
    a["arms"] = json!(t.arms);
    a["certainty"] = json!((t.sure * 100.0).round() / 100.0);
    Ok(a)
}

/// The best star of blades in the front layer of a picture.
fn star(v: &Side, hint: Option<Vec2>) -> Option<Star> {
    let near = v.view.depth.iter().copied().fold(f32::INFINITY, f32::min);
    let far = v.view.depth.iter().copied().filter(|d| d.is_finite()).fold(0.0f32, f32::max);
    let mut best: Option<Star> = None;
    for part in [0.06f32, 0.1, 0.16, 0.24, 0.34] {
        let back = near + (far - near) * part;
        let on = |x: f32, y: f32| { let d = v.depth(x as i32, y as i32); d < back };
        let list: Vec<Vec2> = (0..v.h).step_by(4).flat_map(|y| (0..v.w).step_by(4).map(move |x| vec2(x as f32, y as f32))).filter(|p| on(p.x, p.y)).collect();
        // all that is to be seen in one layer: that is the wall of the thing and nothing in front of it
        let seen = (0..v.h).step_by(4).flat_map(|y| (0..v.w).step_by(4).map(move |x| (x, y))).filter(|(x, y)| v.depth(*x as i32, *y as i32).is_finite()).count();
        if list.len() < 30 || hint.is_none() && list.len() as f32 > 0.85 * seen as f32 { continue; }
        let mean = list.iter().sum::<Vec2>() / list.len() as f32;
        let spread = list.iter().map(|p| p.distance(mean)).fold(0.0f32, f32::max);
        let starts: Vec<Vec2> = match hint { Some(h) => vec![h], None => (-3..=3).flat_map(|a| (-3..=3).map(move |b| vec2(a as f32, b as f32))).map(|d| mean + d * spread * 0.04).collect() };
        for c in starts {
            let reach = list.iter().map(|p| p.distance(c)).fold(0.0f32, f32::max);
            for r in [1.0f32, 0.9, 0.8].map(|k| k * reach) {
                if r < v.w as f32 * 0.04 { continue; }
                let mut fits = vec![];
                for arms in 2..=12 {
                    let turn = Vec2::from_angle(std::f32::consts::TAU / arms as f32);
                    let (mut both, mut one) = (0, 0);
                    for p in list.iter().filter(|p| p.distance(c) < r) {
                        let q = c + turn.rotate(*p - c);
                        if on(q.x, q.y) || on(q.x + 3.0, q.y) || on(q.x - 3.0, q.y) || on(q.x, q.y + 3.0) || on(q.x, q.y - 3.0) { both += 1 }
                        one += 1;
                    }
                    fits.push((arms, both as f32 / one.max(1) as f32));
                }
                // four blades fit onto themselves after half a turn as well: the most arms that fit
                let most = fits.iter().map(|f| f.1).fold(0.0, f32::max);
                let (arms, fit) = fits.iter().copied().filter(|f| f.1 > most - 0.03).next_back().unwrap();
                // every rectangle fits after half a turn: two blades are long and thin
                let slim = if arms == 2 {
                    let (mut a, mut b, mut d) = (0.0, 0.0, 0.0);
                    for p in list.iter().filter(|p| p.distance(c) < r) { let q = *p - c; a += q.x * q.x; b += q.y * q.y; d += q.x * q.y; }
                    let (mid, off) = ((a + b) / 2.0, (((a - b) / 2.0f32).powi(2) + d * d).sqrt());
                    ((((mid + off) / (mid - off).max(1e-3)).sqrt() - 3.0) / 2.0).clamp(0.0, 1.0)
                } else { 1.0 };
                // blades leave air between them; a plate fits onto itself as well but is no rotor
                let filled = list.iter().filter(|p| p.distance(c) < r).count() as f32 * 16.0 / (std::f32::consts::PI * r * r);
                let least = fits.iter().map(|f| f.1).fold(1.0f32, f32::min);
                let sure = slim * ((fit - 0.6) / 0.4).max(0.0) * (r / (v.w as f32 * 0.5)).sqrt().min(1.0) * if filled > 0.8 { 0.4 } else { 0.6 + 0.4 * ((fit - least) * 4.0).min(1.0) };
                if best.as_ref().is_none_or(|b| sure > b.sure) { best = Some(Star { center: c, r, arms, back, sure }); }
            }
        }
    }
    best
}
