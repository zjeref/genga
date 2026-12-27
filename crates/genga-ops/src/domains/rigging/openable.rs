//! Chests, cupboards, doors, drawers: the gap around the lid shows in the picture and in the shape of the model.

use super::cut::*;
use super::*;
use genga_vision::views::Body;

/// Words of the network that open to the front.
const DOORS: &[&str] = &["door", "cupboard", "wardrobe", "refrigerator", "safe", "gate"];
const DRAWERS: &[&str] = &["chest of drawers"];
const PLACES: &[&str] = &["gap", "hinge"];

pub(super) fn rig(s: &mut Session, job: &Job, word: Option<&str>) -> Result<Value> {
    fresh(s, job)?;
    let known = known(job, PLACES)?;
    let e = s.eval();
    let body = Body::of(&s.doc, &e, Some(&job.objects));
    let w = Whole::of(s, &job.objects)?;
    let front = Side::new(&body, Vec3::NEG_Y);
    let lid = known.get("gap").map(|p| p.z).or_else(|| marked(s, &w, job).map(|z| {
        // the marks come from colours and shapes: the gap that is to be seen nearby is more exact
        let (seen, sure) = gap(&body, &front);
        if sure >= 0.5 && (seen - z).abs() < 0.12 * w.bounds().size().z { seen } else { z }
    }));
    let door = group_bounds(s, &w, job, "stiff.door").is_some();
    let (pieces, core) = if lid.is_none() && door {
        doors(s, job, &w, &front, false, known.get("hinge").copied())?
    } else if lid.is_none() && word.is_some_and(|w| DOORS.contains(&w) || DRAWERS.contains(&w)) {
        doors(s, job, &w, &front, word.is_some_and(|w| DRAWERS.contains(&w)), known.get("hinge").copied())?
    } else {
        let (z, sure) = match lid {
            Some(z) => (z, 1.0),
            None => gap(&body, &front),
        };
        if sure < 0.5 {
            // no lid to be seen: maybe it opens to the front
            let (p, c) = if word.is_none() { doors(s, job, &w, &front, false, known.get("hinge").copied())? } else { (vec![], None) };
            // from the ground to the roof and from side to side: that is a wall, not a door
            let b = w.bounds();
            let wall = |p: &Piece| { let c = p.cutter.bounds(); let part = (c.max.min(b.max) - c.min.max(b.min)) / b.size(); part.x > 0.9 && part.z > 0.9 && c.size().y < b.size().y };
            if !known.contains_key("hinge") && p.iter().any(wall) {
                refuse(s, job, Kind::Openable, "all that is to be seen in front is one wall from the ground to the top")?;
                return answer(s, job, &[], 0.0);
            }
            if p.is_empty() {
                s.note("no gap around a lid is to be seen; the height is a guess. Give a point on the gap: \"points\": {\"gap\": [x, y, z]}");
                lid_at(s, job, &w, &front, z, known.get("hinge").copied())?
            } else {
                (p, c)
            }
        } else {
            lid_at(s, job, &w, &front, z, known.get("hinge").copied())?
        }
    };
    if pieces.is_empty() {
        return Err(Error::invalid("no lid or door is to be seen on the front (-Y) of this model. Give a point on the gap around the lid: \"points\": {\"gap\": [x, y, z]}, or pass `kind` \"object\""));
    }
    let names = cut(s, job, pieces, core, Kind::Openable)?;
    answer(s, job, &names, 0.7)
}

/// The height that parts the faces marked as lid from the others, if most of them lie above it.
fn marked(s: &Session, w: &Whole, job: &Job) -> Option<f32> {
    let mut list: Vec<(f32, f32, bool)> = vec![];
    for (k, n) in job.objects.iter().enumerate() {
        let m = s.doc.mesh_of(n).ok()?;
        let g = m.vertex_groups.iter().position(|g| g == "stiff.lid");
        let on = |v: &u32| g.is_some_and(|g| m.deform.weight(*v as usize, g as u32) > 0.5);
        list.extend((0..m.face_count()).map(|f| { let i = w.start[k][1] + f; (w.mesh.face_center(i).z, w.mesh.face_normal_raw(i).length(), m.face_verts(f).iter().all(on)) }));
    }
    list.sort_by(|a, b| a.0.total_cmp(&b.0));
    let all: f32 = list.iter().filter(|l| l.2).map(|l| l.1).sum();
    // the wrong ones: marked below the line, others above it
    let mut wrong: f32 = list.iter().filter(|l| !l.2).map(|l| l.1).sum();
    let mut best = (wrong, 0.0);
    for (z, area, on) in &list {
        wrong += if *on { *area } else { -area };
        if wrong < best.0 { best = (wrong, *z) }
    }
    (all > 0.0 && best.0 < 0.35 * all).then_some(best.1)
}
/// The box around a vertex group of the model, without single faces far away from the others.
pub(super) fn group_bounds(s: &Session, w: &Whole, job: &Job, name: &str) -> Option<Aabb> {
    let mut at: Vec<Vec3> = vec![];
    for (k, n) in job.objects.iter().enumerate() {
        let m = s.doc.mesh_of(n).ok()?;
        let Some(g) = m.vertex_groups.iter().position(|g| g == name) else { continue };
        for v in (0..m.vert_count()).filter(|v| m.deform.weight(*v, g as u32) > 0.5) {
            at.push(w.mesh.positions[w.start[k][0] + v]);
        }
    }
    if at.is_empty() { return None; }
    let mut b = Aabb { min: Vec3::ZERO, max: Vec3::ZERO };
    for i in 0..3 {
        let mut l: Vec<f32> = at.iter().map(|p| p[i]).collect();
        l.sort_by(f32::total_cmp);
        let (lo, hi) = (l[l.len() / 50], l[l.len() - 1 - l.len() / 50]);
        let far = 0.15 * (hi - lo);
        b.min[i] = if l[0] < lo - far { lo } else { l[0] };
        b.max[i] = if l[l.len() - 1] > hi + far { hi } else { l[l.len() - 1] };
    }
    Some(b)
}

/// The height of the gap below a lid and how sure that is.
fn gap(b: &Body, front: &Side) -> (f32, f32) {
    let (lo, size) = (b.bounds.min, b.bounds.size());
    let views = [(1.0, None), (0.5, Some(Vec3::X)), (0.5, Some(Vec3::NEG_X)), (0.4, Some(Vec3::Y))];
    let mut sum = vec![0.0f32; front.h];
    let mut best_front = vec![];
    for (weight, from) in views {
        let other = from.map(|f| Side::new(b, f));
        let v = other.as_ref().unwrap_or(front);
        let (a, z) = (v.at(b.bounds.min), v.at(b.bounds.max));
        let l = v.lines(a.x.min(z.x) as i32..a.x.max(z.x) as i32 + 1, 0..v.h as i32, true);
        // a gap may sit one row higher at one side
        let near = |i: usize| l[i.saturating_sub(1)..(i + 2).min(l.len())].iter().fold(0.0f32, |a, b| a.max(*b));
        sum.iter_mut().enumerate().for_each(|(i, s)| *s += near(i) * weight);
        if from.is_none() { best_front = (0..l.len()).map(near).collect(); }
    }
    let row = |z: f32| front.at(vec3(0.0, lo.y, z)).y.max(0.0) as usize;
    // the edge where front and top meet is a line as well, but lids are rarely that thin
    for (i, s) in sum.iter_mut().enumerate() {
        let k = (front.place(0.0, i as f32 + 0.5, 0.0).z - lo.z) / size.z;
        *s *= 1.0 - 0.6 * ((k - 0.78) / 0.12).clamp(0.0, 1.0) - 0.4 * ((0.45 - k) / 0.15).clamp(0.0, 1.0);
    }
    let (i, most) = top(&sum, row(lo.z + size.z * 0.93)..row(lo.z + size.z * 0.3));
    let z = front.place(0.0, i as f32 + 0.5, 0.0).z;
    if most > 0.55 && best_front[i] > 0.3 { (z, (most / 1.2).min(1.0)) } else { (lo.z + size.z * 0.68, 0.0) }
}

/// Cut a lid off at a height; body and lid become hollow.
fn lid_at(s: &Session, job: &Job, w: &Whole, front: &Side, z: f32, hinge: Option<Vec3>) -> Result<(Vec<Piece>, Option<Mesh>)> {
    let b = w.bounds();
    let size = b.size();
    if !(b.min.z + size.z * 0.05..b.max.z - size.z * 0.02).contains(&z) {
        return Err(Error::invalid(format!("the gap at the height {z:.3} is not on this model: it spans {:.3} to {:.3}", b.min.z, b.max.z)));
    }
    let air = size.max_element() * 0.05;
    let rim = outline(slice(&w.mesh, z));
    if rim.len() < 3 {
        return Err(Error::invalid(format!("nothing is at the height {z:.3} of the gap")));
    }
    let (lo, hi) = rim.iter().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(a, b), p| (a.min(*p), b.max(*p)));
    let wall = (hi - lo).min_element() * 0.055;
    // new faces look like the darkest wood that covers a real part of the model
    let look = dark(s, job, w);
    let mut cutter = block(vec3(b.min.x - air, b.min.y - air, z), b.max + air, &look);
    let row = front.at(vec3(0.0, 0.0, z)).y as i32;
    for ([x0, y0, x1, y1], behind) in front.knobs(size.max_element() * 0.012) {
        let (wide, tall) = ((x1 - x0) as f32 * front.px, (y1 - y0) as f32 * front.px);
        // a lock across the gap stays whole and goes up with the lid
        if y0 < row - 1 && y1 > row + 3 && wide < size.x * 0.4 && tall < size.z * 0.55 {
            let (p, q) = (front.place(x0 as f32 - 1.5, y1 as f32 + 1.5, behind), front.place(x1 as f32 + 1.5, y0 as f32, behind));
            cutter = both(&cutter, &block(vec3(p.x, b.min.y - air, p.z), vec3(q.x, p.y - front.px * 0.5, z + air * 0.5), &look))?;
        }
    }
    let ring = inside(&rim, &rim, wall);
    let mut inner = ring.clone();
    let floor = b.min.z + size.z * 0.07 + wall * 0.5;
    for k in 0..4 {
        let low = outline(slice(&w.mesh, floor + (z - floor) * k as f32 / 4.0));
        if low.len() > 2 { inner = inside(&inner, &low, wall); }
    }
    let core = (inner.len() > 2 && z - floor > size.z * 0.1).then(|| prism(&inner, &|_| floor, &|_| z + air, &look));
    // the lid from inside: follows its outside
    let above = |p: Vec2| {
        [Vec2::ZERO, Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y].iter().map(|d| {
            let q = p + *d * wall;
            w.bvh.ray(q.extend(b.max.z + air), Vec3::NEG_Z, size.z + air).map_or(z, |h| h.position.z)
        }).fold(f32::MAX, f32::min) - wall
    };
    let thick = ring.iter().map(|p| *p).chain([(lo + hi) / 2.0]).map(above).fold(f32::MIN, f32::max) > z + wall * 0.7;
    let vault = (ring.len() > 2 && thick).then(|| prism(&ring, &|_| z - air, &|p| above(p).max(z + wall * 0.05), &look));
    let pivot = hinge.unwrap_or(vec3((lo.x + hi.x) / 2.0, hi.y, z));
    let lid = Piece { name: "lid".into(), cutter, gap: None, core: vault, extra: None, pivot, turn: Quat::IDENTITY, props: vec![("joint", json!("hinge")), ("axis", json!([-1.0, 0.0, 0.0])), ("max", json!(105.0))], most: 0.6 };
    Ok((vec![lid], core))
}

/// A dark place that belongs to a colour that is common on the model.
fn dark(s: &Session, job: &Job, w: &Whole) -> Cover {
    let mut light: Vec<f32> = w.color.iter().map(|c| c.dot(vec3(0.3, 0.59, 0.11))).collect();
    let all = light.clone();
    light.sort_by(f32::total_cmp);
    let want = light.get(light.len() / 5).copied().unwrap_or(0.0);
    Cover::of(s, job, w, |f| (all[f] - want).abs())
}

/// Doors or drawers in the front.
fn doors(s: &Session, job: &Job, w: &Whole, v: &Side, drawers: bool, hinge: Option<Vec3>) -> Result<(Vec<Piece>, Option<Mesh>)> {
    let b = w.bounds();
    let size = b.size();
    let (p, q) = (v.at(b.min), v.at(b.max));
    let (x0, x1, y0, y1) = (p.x.min(q.x) as i32, p.x.max(q.x) as i32, p.y.min(q.y) as i32, p.y.max(q.y) as i32);
    let (wide, tall) = (x1 - x0, y1 - y0);
    // frame: the strongest line near each side
    let columns = v.lines(0..v.w as i32, y0 + tall / 8..y1 - tall / 8, false);
    let at = |v: &[f32], from: i32, to: i32| top(v, from.max(0) as usize..to.max(0) as usize);
    let edge = |found: (usize, f32), else_: i32| if found.1 > 0.4 { (found.0 as i32, true) } else { (else_, false) };
    let (l, fl) = edge(at(&columns, x0 + wide / 60, x0 + wide / 5), x0 + wide * 3 / 100);
    let (r, fr) = edge(at(&columns, x1 - wide / 5, x1 - wide / 60), x1 - wide * 3 / 100);
    let rows = v.lines(l + (r - l) / 20..r - (r - l) / 20, 0..v.h as i32, true);
    let (t, ft) = edge(at(&rows, y0 + tall / 60, y0 + tall / 5), y0 + tall * 3 / 100);
    let (u, _) = edge(at(&rows, y1 - tall / 5, y1 - tall / 60), y1 - tall * 4 / 100);
    let lines = |v: &[f32], a: i32, b: i32, least: f32| {
        let apart = ((b - a) as f32 * 0.12) as i32;
        let mut cuts = vec![a, b];
        loop {
            let best = (a..b).filter(|i| cuts.iter().all(|c| (c - i).abs() > apart)).map(|i| (i, v[i as usize])).max_by(|a, b| a.1.total_cmp(&b.1));
            match best { Some((i, s)) if s > least && cuts.len() < 8 => cuts.push(i), _ => break }
        }
        cuts.sort();
        cuts
    };
    // a door that is marked needs no lines
    let mark = group_bounds(s, w, job, "stiff.door").filter(|_| !drawers).map(|m| (v.at(m.min), v.at(m.max)));
    let ((l, fl), (r, fr), (t, ft), u) = match mark {
        Some((p, q)) => ((p.x.min(q.x) as i32, true), (p.x.max(q.x) as i32, true), (p.y.min(q.y) as i32, true), p.y.max(q.y) as i32),
        None => ((l, fl), (r, fr), (t, ft), u),
    };
    let ys = if mark.is_some() { vec![t, u] } else { lines(&rows, t, u, 0.6) };
    // doors meet in the middle; drawers may stand side by side as well
    let mid = at(&columns, l + (r - l) * 2 / 5, l + (r - l) * 3 / 5);
    let xs = if drawers || mid.1 < 0.45 || mark.is_some() { if drawers { lines(&columns, l, r, 0.7) } else { vec![l, r] } } else { vec![l, mid.0 as i32, r] };
    let look = dark(s, job, w);
    let knobs = v.knobs(size.max_element() * 0.008);
    let single = size.y < 0.2 * size.x.min(size.z);
    if single && !(fl && fr && ft) && xs.len() == 2 {
        // a door leaf without a frame: all of it turns
        let left = knob_side(&knobs, l, r, y0, y1) <= 0;
        let x = if left { b.max.x } else { b.min.x };
        let all = block(b.min - size * 0.1, b.max + size * 0.1, &look);
        let p = Piece { name: if left { "door_L" } else { "door_R" }.into(), cutter: all, gap: None, core: None, extra: None, pivot: hinge.unwrap_or(vec3(x, b.center().y, b.min.z)), turn: Quat::IDENTITY, props: door_props(left), most: 1.0 };
        return Ok((vec![p], None));
    }
    // the wall that the doors are in, without handles
    let mut deep: Vec<f32> = (l..r).step_by(5).flat_map(|x| (t..u).step_by(5).map(move |y| (x, y))).map(|(x, y)| v.depth(x, y)).filter(|d| d.is_finite()).collect();
    deep.sort_by(f32::total_cmp);
    let Some(wall) = deep.get(deep.len() / 2).copied() else { return Ok((vec![], None)) };
    let face = v.place(0.0, 0.0, wall).y;
    let thick = if single { size.y * 1.2 } else { (size.y * 0.08).min(size.x * 0.06) };
    let mut out = vec![];
    let mut core: Option<Mesh> = None;
    for j in 0..ys.len() - 1 {
        for i in 0..xs.len() - 1 {
            let (a, c) = (v.place(xs[i] as f32 + 0.5, ys[j + 1] as f32 + 0.5, wall), v.place(xs[i + 1] as f32 + 0.5, ys[j] as f32 + 0.5, wall));
            let (lo, hi) = (vec3(a.x.min(c.x), b.min.y - size.y * 0.1, a.z.min(c.z)), vec3(a.x.max(c.x), face + thick, a.z.max(c.z)));
            if !single {
                let rim = (hi - lo).with_y(0.0).max_element() * 0.03;
                let room = block(vec3(lo.x + rim, face + thick * 0.5, lo.z + rim), vec3(hi.x - rim, b.max.y - size.y * 0.08, hi.z - rim), &look);
                core = Some(match core { None => room, Some(c) => both(&c, &room)? });
            }
            let slab = block(lo, hi, &look);
            if drawers {
                let rim = (hi - lo).with_y(0.0).min_element() * 0.06;
                let (p, q) = (vec3(lo.x + rim, face + thick * 0.5, lo.z + rim), vec3(hi.x - rim, b.max.y - size.y * 0.12, hi.z - rim * 2.0));
                let tray = genga_geo::boolean::boolean(&block(p, q, &look), &[(&block(p + vec3(rim, thick * 0.6, rim), q + vec3(-rim, -rim, rim), &look), Affine3A::IDENTITY)], BooleanOp::Difference)?;
                out.push(Piece { name: "drawer".into(), cutter: slab, gap: None, core: None, extra: Some(tray), pivot: vec3((lo.x + hi.x) / 2.0, face, (lo.z + hi.z) / 2.0), turn: Quat::IDENTITY, props: vec![("joint", json!("slide")), ("axis", json!([0.0, -1.0, 0.0])), ("max", json!(num(size.y * 0.6)))], most: 1.0 / 3.0 });
                continue;
            }
            let left = if xs.len() == 3 { hi.x > b.center().x + size.x * 0.1 } else { knob_side(&knobs, xs[i], xs[i + 1], ys[j], ys[j + 1]) <= 0 };
            let x = if left { hi.x } else { lo.x };
            out.push(Piece { name: if left { "door_L" } else { "door_R" }.into(), cutter: slab, gap: None, core: None, extra: None, pivot: hinge.unwrap_or(vec3(x, face, lo.z)), turn: Quat::IDENTITY, props: door_props(left), most: 1.0 / 3.0 });
        }
    }
    Ok((out, core))
}
fn door_props(left: bool) -> Vec<(&'static str, Value)> {
    vec![("joint", json!("hinge")), ("axis", json!([0.0, 0.0, if left { 1.0 } else { -1.0 }])), ("max", json!(110.0))]
}
/// On which side of a door its handle is: -1 = in the picture left, 0 = none. Seen from the front the asset's
/// left is at the right side of the picture, so a handle on the left of the picture means a hinge at the asset's left.
fn knob_side(knobs: &[([i32; 4], f32)], x0: i32, x1: i32, y0: i32, y1: i32) -> i32 {
    let mid = (x0 + x1) / 2;
    knobs.iter().filter(|(k, _)| k[0] >= x0 && k[2] <= x1 && k[1] >= y0 && k[3] <= y1 && k[2] - k[0] < (x1 - x0) / 3).map(|(k, _)| (k[0] + k[2]) / 2 - mid).max_by_key(|d| d.abs()).unwrap_or(0).signum()
}
