//! Points of curves: single values without a detour through JSON, and the handles that follow
//! from their neighbours (AUTO, VECTOR, ALIGNED).

use crate::host::Val;
use genga_core::*;

/// `splines[2].points[5].co` -> (2, 5, "co")
fn parts(path: &str) -> Option<(usize, usize, &str)> {
    let (i, rest) = path.strip_prefix("splines[")?.split_once("].points[")?;
    let (j, field) = rest.split_once("].")?;
    Some((i.parse().ok()?, j.parse().ok()?, field))
}

pub fn get(c: &Curve, path: &str) -> Option<Val> {
    if let Some((i, j, field)) = parts(path) {
        let p = c.splines.get(i)?.points.get(j)?;
        let vec = |v: Vec3| Some(Val::F(v.to_array().to_vec()));
        return match field {
            "co" => vec(p.co),
            "handle_left" => vec(p.handle_left),
            "handle_right" => vec(p.handle_right),
            "radius" => Some(Value::from(p.radius).into()),
            "tilt" => Some(Value::from(p.tilt).into()),
            "weight" => Some(Value::from(p.weight).into()),
            _ => None,
        };
    }
    if path.starts_with("splines[") && path.ends_with("].type") {
        let i: usize = path[8..path.len() - 6].parse().ok()?;
        return serde_json::to_value(c.splines.get(i)?.kind).ok().map(Val::J);
    }
    None
}

pub fn count(c: &Curve, path: &str) -> Option<usize> {
    let i: usize = path.strip_prefix("splines[")?.strip_suffix("].points")?.parse().ok()?;
    Some(c.splines.get(i)?.points.len())
}

/// Returns false when this value has to go the long way.
pub fn set(c: &mut Curve, path: &str, v: &Val, picked: bool) -> bool {
    let Some((i, j, field)) = parts(path) else { return false };
    let Some(s) = c.splines.get_mut(i) else { return false };
    let Some(p) = s.points.get_mut(j) else { return false };
    let nums: Vec<f32> = match v {
        Val::F(v) => v.clone(),
        Val::I(v) => v.iter().map(|x| *x as f32).collect(),
        Val::J(Value::Array(a)) => a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect(),
        Val::J(x) => x.as_f64().map(|x| x as f32).into_iter().collect(),
    };
    let vec = <[f32; 3]>::try_from(&nums[..]).map(Vec3::from);
    let one = || (nums.len() == 1).then(|| nums[0]);
    match (field, vec, one()) {
        ("co", Ok(v), _) => p.co = v,
        ("handle_left", Ok(v), _) => p.handle_left = v,
        ("handle_right", Ok(v), _) => p.handle_right = v,
        ("radius", _, Some(x)) => p.radius = x,
        ("tilt", _, Some(x)) => p.tilt = x,
        ("weight", _, Some(x)) => p.weight = x,
        ("handle_left_type" | "handle_right_type", _, _) => {
            let Val::J(v) = v else { return false };
            let Ok(t) = serde_json::from_value(v.clone()) else { return false };
            if field == "handle_left_type" { p.handle_left_type = t } else { p.handle_right_type = t }
        }
        _ => return false,
    }
    if !matches!(field, "radius" | "tilt" | "weight") {
        let n = s.points.len();
        for k in [j + n - 1, j, j + 1] {
            handles(s, k % n, picked);
        }
    }
    true
}

pub fn all_handles(c: &mut Curve, picked: bool) {
    for s in &mut c.splines {
        for i in 0..s.points.len() {
            handles(s, i, picked);
        }
    }
}

/// Place the handles of one point like Blender does. `picked`: the point is selected in edit mode.
fn handles(s: &mut Spline, i: usize, picked: bool) {
    if s.kind != SplineKind::Bezier {
        return;
    }
    let n = s.points.len();
    let at = |k: usize| s.points[k].co;
    let co = at(i);
    let prev = if i > 0 { Some(at(i - 1)) } else if s.use_cyclic && n > 1 { Some(at(n - 1)) } else { None };
    let next = if i + 1 < n { Some(at(i + 1)) } else if s.use_cyclic && n > 1 { Some(at(0)) } else { None };
    let (prev, next) = match (prev, next) {
        (Some(a), Some(b)) => (a, b),
        (Some(a), None) => (a, co * 2.0 - a),
        (None, Some(b)) => (co * 2.0 - b, b),
        (None, None) => return,
    };
    let (a, b) = (co - prev, next - co);
    let (la, lb) = (a.length().max(1e-20), b.length().max(1e-20));
    let t = a / la + b / lb;
    let len = t.length() * 2.5614;
    let p = &mut s.points[i];
    for (left, ty) in [(true, p.handle_left_type), (false, p.handle_right_type)] {
        let to = match ty {
            HandleType::Vector => (if left { prev - co } else { next - co }) / 3.0,
            HandleType::Auto | HandleType::AutoClamped if len > 0.0 => if left { -t * (la / len) } else { t * (lb / len) },
            _ => continue,
        };
        if left { p.handle_left = co + to } else { p.handle_right = co + to }
    }
    use HandleType::{Aligned, Free};
    let (l, r) = (p.handle_left - co, p.handle_right - co);
    let len = |v: Vec3| if v.length() > 0.0 { v.length() } else { 1.0 };
    match (p.handle_left_type, p.handle_right_type) {
        (Aligned, Free) | (Free, Aligned) => {}
        (Aligned, Aligned) if picked && l.length() > 1e-6 => p.handle_right = co - l.normalize() * len(r),
        (Aligned, _) if r.length() > 1e-6 => p.handle_left = co - r.normalize() * len(l),
        (_, Aligned) if l.length() > 1e-6 => p.handle_right = co - l.normalize() * len(r),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers measured in Blender 5.3.
    #[test]
    fn handles_follow_the_neighbours() {
        let mut s = Spline { kind: SplineKind::Bezier, points: [vec3(0.0, 0.0, 0.0), vec3(1.0, 0.0, 1.0), vec3(2.0, 0.0, 0.0)].map(|co| CurvePoint { co, ..Default::default() }).to_vec(), ..Default::default() };
        let mut c = Curve { splines: vec![s.clone()], ..Default::default() };
        all_handles(&mut c, false);
        let near = |a: Vec3, b: [f32; 3]| assert!((a - Vec3::from(b)).length() < 2e-3, "{a} {b:?}");
        near(c.splines[0].points[0].handle_left, [-0.39, 0.0, -0.39]);
        near(c.splines[0].points[1].handle_left, [0.448, 0.0, 1.0]);
        near(c.splines[0].points[1].handle_right, [1.552, 0.0, 1.0]);
        // both ALIGNED: the left one follows the right one and keeps its length
        s = c.splines[0].clone();
        let p = &mut s.points[1];
        (p.handle_left_type, p.handle_right_type, p.handle_left) = (HandleType::Aligned, HandleType::Aligned, vec3(0.0, 0.0, 2.0));
        handles(&mut s, 1, false);
        near(s.points[1].handle_left, [-0.414, 0.0, 1.0]);
        // moving a point moves the handles of its neighbours too
        assert!(set(&mut c, "splines[0].points[1].co", &Val::F(vec![1.0, 0.0, 3.0]), false));
        near(c.splines[0].points[0].handle_right, [0.39, 0.0, 1.171]);
    }
}
