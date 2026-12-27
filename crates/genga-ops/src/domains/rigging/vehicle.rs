//! Cars, carts, bicycles: a wheel stands on the ground and is round, seen from the side.

use super::cut::*;
use super::openable::group_bounds;
use super::*;
use genga_vision::views::Body;

/// Seen from one side.
#[derive(Clone, Copy, Debug)]
struct Round {
    /// centre along Y and Z
    at: Vec2,
    r: f32,
    sure: f32,
}
struct Wheel {
    center: Vec3,
    r: f32,
    /// from the inside to the outside, along X
    x: [f32; 2],
    name: Option<String>,
}

pub(super) fn rig(s: &mut Session, job: &Job) -> Result<Value> {
    fresh(s, job)?;
    let known = known(job, &["wheel_FL", "wheel_FR", "wheel_BL", "wheel_BR", "wheel_F", "wheel_B"])?;
    let e = s.eval();
    let body = Body::of(&s.doc, &e, Some(&job.objects));
    let w = Whole::of(s, &job.objects)?;
    let (b, size) = (w.bounds(), w.bounds().size());
    if size.x > 1.8 * size.y {
        s.note(format!("this vehicle is much longer from side to side than from front to back, but it has to look to -Y. Turn it with object.transform {{\"objects\": \"{0}\", \"rotation\": [0, 0, 90]}} (or -90), then object.apply {{\"objects\": \"{0}\", \"rotation\": true}}, and call this again", job.objects[0]));
    }
    let sides = [Side::new(&body, Vec3::X), Side::new(&body, Vec3::NEG_X)];
    let mut wheels: Vec<Wheel> = vec![];
    // marked ones first
    let marks: IndexSet<String> = job.objects.iter().flat_map(|n| s.doc.mesh_of(n).unwrap().vertex_groups.iter().filter(|g| g.starts_with("stiff.wheel")).cloned().collect::<Vec<_>>()).collect();
    for n in &marks {
        if let Some(m) = group_bounds(s, &w, job, n) {
            wheels.push(Wheel { center: m.center(), r: m.size().y.max(m.size().z) / 2.0, x: [m.min.x, m.max.x], name: Some(n["stiff.".len()..].into()) });
        }
    }
    if wheels.is_empty() {
        let found = rounds(&w, &sides, &known);
        for c in &found {
            wheels.extend(at_sides(&w, &sides, c));
        }
    }
    if wheels.is_empty() {
        return Err(Error::invalid("no wheels that stand on the ground are to be seen from the side (X). The model has to stand upright and look to -Y. Give the centres in `points`: {\"wheel_FL\": [x, y, z]}, or pass `kind` \"object\""));
    }
    // names: front and back, left and right; the axles in between are numbered
    let mut axles: Vec<f32> = wheels.iter().map(|w| w.center.y).collect();
    axles.sort_by(f32::total_cmp);
    axles.dedup_by(|a, b| (*a - *b).abs() < size.y * 0.04);
    let last = axles.len() - 1;
    let mut pieces = vec![];
    for c in &wheels {
        let i = axles.iter().enumerate().min_by(|a, b| (a.1 - c.center.y).abs().total_cmp(&(b.1 - c.center.y).abs())).unwrap().0;
        let side = if c.x[0] > b.center().x { "L" } else if c.x[1] < b.center().x { "R" } else { "" };
        let front = last > 0 && i == 0;
        let row = if front { "F".to_string() } else if i == last { "B".into() } else { format!("M{i}") };
        let name = c.name.clone().unwrap_or(format!("wheel_{row}{side}"));
        let rubber = Cover::of(s, job, &w, |f| { let p = w.mesh.face_center(f); (p - vec3((c.x[0] + c.x[1]) / 2.0, c.center.y, c.center.z - c.r)).length() });
        let out = if c.center.x >= b.center().x { 1 } else { 0 };
        let (mut p, mut q) = (vec3(c.x[0], c.center.y, c.center.z), vec3(c.x[1], c.center.y, c.center.z));
        let far = size.x * 0.004;
        if side.is_empty() { p.x -= far; q.x += far } else if out == 1 { q.x += far } else { p.x -= far }
        let cutter = drum(p, q, c.r * 1.012, &rubber);
        // room around the wheel, and a little behind it
        let (mut p2, mut q2) = (p, q);
        if !side.is_empty() { if out == 1 { p2.x -= far * 2.0; q2.x += size.x * 0.02 } else { q2.x += far * 2.0; p2.x -= size.x * 0.02 } }
        let gap = drum(p2, q2, c.r * 1.05, &rubber);
        pieces.push(Piece {
            name, cutter, gap: Some(gap), core: None, extra: None, pivot: c.center, turn: Quat::IDENTITY,
            props: vec![("joint", json!("wheel")), ("axis", json!([1.0, 0.0, 0.0])), ("radius", json!(num(c.r))), ("steer", json!(front || last > 0 && axles[i] < axles[0] + size.y * 0.04))], most: 1.0,
        });
    }
    let names = cut(s, job, pieces, None, Kind::Vehicle)?;
    answer(s, job, &names, 1.0)
}

/// Circles that stand on the ground, seen from the side.
fn rounds(w: &Whole, sides: &[Side; 2], known: &BTreeMap<String, Vec3>) -> Vec<Round> {
    let (b, size) = (w.bounds(), w.bounds().size());
    let rate = |at: Vec2, r: f32| sides.iter().map(|s| circle(s, at, r, size.length())).sum::<f32>() / 2.0;
    let mut out: Vec<Round> = vec![];
    if !known.is_empty() {
        for p in known.values() {
            let r = p.z - b.min.z;
            if r > 0.0 && out.iter().all(|c| (c.at.x - p.y).abs() > r * 0.5) { out.push(Round { at: vec2(p.y, p.z), r, sure: 1.0 }); }
        }
        return out;
    }
    // every place where something touches the ground
    let n = 200;
    let mut low = vec![f32::INFINITY; n];
    for p in w.mesh.positions.iter() {
        let i = (((p.y - b.min.y) / size.y.max(1e-6)) * (n - 1) as f32) as usize;
        low[i] = low[i].min(p.z - b.min.z);
    }
    let on: Vec<bool> = low.iter().map(|z| *z < size.z * 0.03).collect();
    let mut i = 0;
    let mut all: Vec<Round> = vec![];
    while i < n {
        if !on[i] { i += 1; continue; }
        let mut j = i;
        // a tread may touch at two places
        while j + 1 < n && (on[j + 1] || (j + 3 < n && (on[j + 2] || on[j + 3]))) { j += 1; }
        let (y0, y1) = (b.min.y + size.y * i as f32 / n as f32, b.min.y + size.y * (j + 1) as f32 / n as f32);
        let mid = (y0 + y1) / 2.0;
        let mut best = Round { at: Vec2::ZERO, r: 0.0, sure: 0.0 };
        let (least, most) = (size.y.max(size.z) * 0.025, (size.z * 0.52).min(size.y * 0.5));
        let mut r = least;
        while r < most {
            for k in -4..=4 {
                for d in [-0.04f32, 0.0, 0.04] {
                    let at = vec2(mid + k as f32 * 0.05 * r, b.min.z + r * (1.0 + d));
                    let v = rate(at, r);
                    // a larger circle is the harder match
                    if v * (1.0 + 0.15 * r / most) > best.sure * (1.0 + 0.15 * best.r / most) { best = Round { at, r, sure: v }; }
                }
            }
            r *= 1.035;
        }
        // finer
        for (step, _) in [(0.015f32, 0), (0.006, 0)] {
            let start = best;
            for a in -2..=2 { for c in -2..=2 { for d in -2..=2 {
                let r = start.r * (1.0 + a as f32 * step);
                let at = start.at + vec2(c as f32, d as f32) * step * start.r;
                let v = rate(at, r);
                if v > best.sure { best = Round { at, r, sure: v }; }
            } } }
        }
        all.push(best);
        i = j + 1;
    }
    all.sort_by(|a, b| b.sure.total_cmp(&a.sure));
    for c in all {
        if c.sure > 0.42 && out.iter().all(|o| o.at.distance(c.at) > (o.r + c.r) * 0.75) { out.push(c); }
    }
    out
}
/// How much of a circle is an edge in the picture, 0..1.
fn circle(v: &Side, at: Vec2, r: f32, size: f32) -> f32 {
    const N: usize = 48;
    let c = v.at(vec3(0.0, at.x, at.y));
    let r = r / v.px;
    let mut hit = 0.0;
    for i in 0..N {
        let d = Vec2::from_angle(i as f32 / N as f32 * std::f32::consts::TAU);
        let (p, q) = (c + d * (r - 2.0), c + d * (r + 2.0));
        let (a, b) = (v.depth(p.x as i32, p.y as i32), v.depth(q.x as i32, q.y as i32));
        hit += match (a.is_finite(), b.is_finite()) {
            (true, false) => 1.0,
            (true, true) => {
                let step = (((a - b).abs() - size * 0.002) / (size * 0.006)).clamp(0.0, 1.0);
                let color = ((v.color(p.x as i32, p.y as i32).distance(v.color(q.x as i32, q.y as i32)) - 0.1) / 0.2).clamp(0.0, 1.0);
                step.max(color)
            }
            _ => 0.0,
        };
    }
    hit / N as f32
}

/// The wheel or the pair of wheels at a circle: how wide they are shows where they touch the ground.
fn at_sides(w: &Whole, sides: &[Side; 2], c: &Round) -> Vec<Wheel> {
    let (b, size) = (w.bounds(), w.bounds().size());
    let mid = b.center().x;
    // where the lowest part of the tyre is
    let low = |p: Vec3| (p.y - c.at.x).abs() < c.r * 0.6 && p.z < c.at.y - c.r * 0.72;
    let mut x: Vec<[f32; 2]> = w.mesh.edges.iter().map(|e| e.map(|v| w.mesh.positions[v as usize])).filter(|[a, b]| low(*a) && low(*b)).map(|[a, b]| [a.x.min(b.x), a.x.max(b.x)]).collect();
    x.sort_by(|a, b| a[0].total_cmp(&b[0]));
    if x.is_empty() {
        return vec![];
    }
    let mut groups: Vec<[f32; 2]> = vec![];
    for v in x {
        match groups.last_mut() { Some(g) if v[0] - g[1] < size.x * 0.12 => g[1] = g[1].max(v[1]), _ => groups.push(v) }
    }
    groups.retain(|g| g[1] - g[0] > size.x * 0.01);
    let outer = |k: usize| {
        // the nearest thing in the lower half of the wheel: hub or tyre, but no mudguard
        let v = &sides[k];
        let p = v.at(vec3(0.0, c.at.x, c.at.y));
        let r = (c.r / v.px * 0.8) as i32;
        let near = (-r..=r).step_by(2).flat_map(|a| (0..=r).step_by(2).map(move |b| (a, b))).filter(|(a, b)| a * a + b * b < r * r).map(|(a, b)| v.depth(p.x as i32 + a, p.y as i32 + b)).fold(f32::INFINITY, f32::min);
        v.place(p.x, p.y, near).x
    };
    groups.iter().enumerate().filter_map(|(i, g)| {
        let m = (g[0] + g[1]) / 2.0;
        let mut x = *g;
        if groups.len() > 1 || (m - mid).abs() > size.x * 0.2 {
            // of twins on one side only the outer ones are seen; both turn together
            if m > mid && i + 1 == groups.len() { x[1] = x[1].max(outer(0)); }
            if m < mid && i == 0 { x[0] = x[0].min(outer(1)); }
        } else {
            x = [x[0].min(outer(1)), x[1].max(outer(0))];
        }
        (x[1] > x[0]).then(|| Wheel { center: vec3((x[0] + x[1]) / 2.0, c.at.x, c.at.y), r: c.r, x, name: None })
    }).collect()
}
