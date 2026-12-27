//! Work on existing keyframes: smooth, clean, decimate, bake. The window calls the functions on
//! single curves with the keys that are selected there; the operators take whole paths.

use super::*;
use schemars::JsonSchema;
use serde::Deserialize;

/// Even out the chosen keys: each goes towards the mean of itself and its neighbours, weighted by
/// their distance in time.
pub fn smooth(c: &mut FCurve, on: &[bool], strength: f32, times: u32) {
    for _ in 0..times {
        let k: Vec<(f32, f32)> = c.keyframes.iter().map(|k| (k.frame, k.value)).collect();
        for i in 1..k.len().saturating_sub(1) {
            if !on.get(i).copied().unwrap_or(true) {
                continue;
            }
            let (a, b, n) = (k[i - 1], k[i], k[i + 1]);
            // what the straight line between the neighbours says here
            let line = a.1 + (n.1 - a.1) * (b.0 - a.0) / (n.0 - a.0).max(1e-6);
            let dy = (line - b.1) * 0.5 * strength.clamp(0.0, 1.0);
            let q = &mut c.keyframes[i];
            q.value += dy;
            q.handle_left[1] += dy;
            q.handle_right[1] += dy;
        }
    }
    c.update_handles();
}

/// Drop chosen keys that do nothing: those with the value of the key before and the key after.
pub fn clean(c: &mut FCurve, on: &[bool], threshold: f32) -> usize {
    let old = std::mem::take(&mut c.keyframes);
    let n = old.len();
    for (i, k) in old.iter().enumerate() {
        let before = c.keyframes.last().is_some_and(|p| (p.value - k.value).abs() <= threshold);
        let after = old.get(i + 1).is_none_or(|x| (x.value - k.value).abs() <= threshold);
        if !(before && after && on.get(i).copied().unwrap_or(true)) {
            c.keyframes.push(k.clone());
        }
    }
    c.update_handles();
    n - c.keyframes.len()
}

/// The best handles for one stretch of a curve given by samples, and its largest error.
fn fit(a: (f32, f32), b: (f32, f32), samples: &[(f32, f32)]) -> ([f32; 2], f32) {
    // handles a third of the way: time runs evenly, so this is a linear least squares problem
    let dur = (b.0 - a.0) as f64;
    let (mut aa, mut ab, mut bb, mut ar, mut br) = (1e-9f64, 0.0f64, 1e-9f64, 0.0f64, 0.0f64);
    let basis = |t: f32| {
        let u = (t - a.0) as f64 / dur;
        let r = 1.0 - u;
        (3.0 * r * r * u, 3.0 * r * u * u, r * r * r * a.1 as f64 + u * u * u * b.1 as f64)
    };
    for s in samples {
        let (p, q, rest) = basis(s.0);
        let y = s.1 as f64 - rest;
        (aa, ab, bb, ar, br) = (aa + p * p, ab + p * q, bb + q * q, ar + p * y, br + q * y);
    }
    let det = aa * bb - ab * ab;
    let (h1, h2) = if det.abs() < 1e-12 || samples.len() < 2 {
        let d = (b.1 - a.1) as f64;
        (a.1 as f64 + d / 3.0, b.1 as f64 - d / 3.0)
    } else {
        ((ar * bb - br * ab) / det, (br * aa - ar * ab) / det)
    };
    let worst = samples.iter().map(|s| {
        let (p, q, rest) = basis(s.0);
        (rest + p * h1 + q * h2 - s.1 as f64).abs()
    }).fold(0.0, f64::max);
    ([h1 as f32, h2 as f32], worst as f32)
}

/// Remove as many of the chosen keys as possible while the curve stays within `error` of what it
/// was, or until only `keep` (0..1) of them are left. Handles are fitted to the old curve.
pub fn decimate(c: &mut FCurve, on: &[bool], error: f32, keep: Option<f32>) -> usize {
    let n = c.keyframes.len();
    if n < 3 {
        return 0;
    }
    let mods = std::mem::take(&mut c.modifiers);
    let old = c.clone();
    let samples = |a: f32, b: f32| -> Vec<(f32, f32)> {
        let m = ((b - a).ceil() as usize * 2).clamp(6, 400);
        (1..m).map(|i| a + (b - a) * i as f32 / m as f32).map(|t| (t, old.eval(t))).collect()
    };
    let at = |i: usize| (old.keyframes[i].frame, old.keyframes[i].value);
    let cost = |a: usize, b: usize| fit(at(a), at(b), &samples(at(a).0, at(b).0)).1;
    let mut prev: Vec<usize> = (0..n).map(|i| i.wrapping_sub(1)).collect();
    let mut next: Vec<usize> = (1..=n).collect();
    let free = |i: usize| i > 0 && i + 1 < n && on.get(i).copied().unwrap_or(true);
    let chosen = (0..n).filter(|i| free(*i)).count();
    let goal = keep.map(|k| (chosen as f32 * (1.0 - k.clamp(0.0, 1.0))).round() as usize);
    let mut costs: Vec<f32> = (0..n).map(|i| if free(i) { cost(i - 1, i + 1) } else { f32::INFINITY }).collect();
    let mut gone = vec![false; n];
    let mut removed = 0;
    // a heap with stale entries: an entry counts when its cost is still the current one
    let bits = |f: f32| f.max(0.0).to_bits();
    let mut heap: std::collections::BinaryHeap<std::cmp::Reverse<(u32, usize)>> = (0..n).filter(|i| free(*i)).map(|i| std::cmp::Reverse((bits(costs[i]), i))).collect();
    while let Some(std::cmp::Reverse((k, i))) = heap.pop() {
        if gone[i] || k != bits(costs[i]) {
            continue;
        }
        if goal.map_or(costs[i] > error, |g| removed >= g) {
            break;
        }
        gone[i] = true;
        removed += 1;
        let (a, b) = (prev[i], next[i]);
        next[a] = b;
        prev[b] = a;
        for j in [a, b] {
            if free(j) {
                costs[j] = cost(prev[j], next[j]);
                heap.push(std::cmp::Reverse((bits(costs[j]), j)));
            }
        }
    }
    if removed > 0 {
        let left: Vec<usize> = (0..n).filter(|i| !gone[*i]).collect();
        let mut keys: Vec<Keyframe> = left.iter().map(|i| old.keyframes[*i].clone()).collect();
        for (j, w) in left.windows(2).enumerate() {
            if w[1] == w[0] + 1 {
                continue;
            }
            let (a, b) = (at(w[0]), at(w[1]));
            let (h, _) = fit(a, b, &samples(a.0, b.0));
            let third = (b.0 - a.0) / 3.0;
            keys[j].interpolation = Interpolation::Bezier;
            keys[j].handle_right = [a.0 + third, h[0]];
            keys[j + 1].handle_left = [b.0 - third, h[1]];
        }
        for (j, i) in left.iter().enumerate() {
            // fitted handles may not be recomputed; untouched sides stay what they were
            let (l, r) = (*i > 0 && gone[*i - 1], *i + 1 < n && gone[*i + 1]);
            if l || r {
                (keys[j].handle_left_type, keys[j].handle_right_type) = (HandleType::Free, HandleType::Free);
            }
        }
        c.keyframes = keys;
    }
    c.modifiers = mods;
    removed
}

/// Replace the curve between two frames by a key every `step` frames; modifiers go into the keys.
pub fn bake(c: &mut FCurve, from: f32, to: f32, step: f32) {
    let step = step.max(0.01);
    let n = ((to - from) / step + 1e-3).floor().max(0.0) as usize;
    let new: Vec<(f32, f32)> = (0..=n).map(|i| from + i as f32 * step).map(|t| (t, c.eval(t))).collect();
    c.keyframes.retain(|k| k.frame < from - 1e-3 || k.frame > to + 1e-3);
    for (t, v) in new {
        c.insert(t, v, Interpolation::Bezier);
    }
    c.modifiers.clear();
    c.update_handles();
}

/// Which curves an operator is about.
fn each(s: &mut Session, objects: Option<Names>, kind: Option<String>, name: Option<String>, path: Option<String>, mut f: impl FnMut(&mut FCurve) -> usize) -> Result<Value> {
    let owners: Vec<(Kind, String)> = match (kind, name) {
        (None, None) => s.targets(objects.as_ref())?.into_iter().map(|o| (Kind::Object, o)).collect(),
        (k, n) => {
            let k = k.map_or(Ok(Kind::Object), |k| Kind::parse(&k))?;
            vec![(k, n.unwrap_or_default())]
        }
    };
    let mut actions = IndexSet::new();
    for (k, n) in &owners {
        actions.extend(s.doc.animation(*k, n)?.action.clone().filter(|a| s.doc.actions.contains_key(a)));
    }
    let (mut curves, mut keys, mut changed) = (0, 0, 0);
    for a in &actions {
        for c in s.doc.action_mut(a)?.fcurves.iter_mut().filter(|c| path.as_ref().is_none_or(|p| matches(p, &c.data_path))) {
            changed += f(c);
            curves += 1;
            keys += c.keyframes.len();
        }
    }
    if curves == 0 {
        return Err(Error::invalid(match path {
            Some(p) => format!("no animation curve matches {p:?}; anim.info lists them"),
            None => "nothing here is animated; anim.key makes keys".into(),
        }));
    }
    Ok(json!({ "curves": curves, "keys": keys, "changed": changed }))
}

/// Smooth jittery animation curves: keys move towards their neighbours, their number stays.
#[derive(Deserialize, JsonSchema)]
struct SmoothKeys {
    /// objects (default: the selection)
    objects: Option<Names>,
    /// other datablocks: "material", "light"...
    kind: Option<String>,
    /// name of that datablock
    name: Option<String>,
    /// only curves with this path, e.g. "location"; * is allowed
    path: Option<String>,
    /// 0..1 (default 1)
    strength: Option<f32>,
    /// how often (default 1)
    times: Option<u32>,
}
fn smooth_op(s: &mut Session, p: SmoothKeys) -> Result<Value> {
    each(s, p.objects, p.kind, p.name, p.path, |c| {
        smooth(c, &[], p.strength.unwrap_or(1.0), p.times.unwrap_or(1).min(1000));
        c.keyframes.len()
    })
}
/// Remove keys that change nothing because the value stays the same around them.
#[derive(Deserialize, JsonSchema)]
struct CleanKeys {
    /// objects (default: the selection)
    objects: Option<Names>,
    /// other datablocks: "material", "light"...
    kind: Option<String>,
    /// name of that datablock
    name: Option<String>,
    /// only curves with this path; * is allowed
    path: Option<String>,
    /// largest difference that still counts as the same (default 0.001)
    threshold: Option<f32>,
}
fn clean_op(s: &mut Session, p: CleanKeys) -> Result<Value> {
    each(s, p.objects, p.kind, p.name, p.path, |c| clean(c, &[], p.threshold.unwrap_or(1e-3).max(0.0)))
}
/// Thin out dense (captured or baked) keys: fewer keys with fitted handles, nearly the same curve.
#[derive(Deserialize, JsonSchema)]
struct DecimateKeys {
    /// objects (default: the selection)
    objects: Option<Names>,
    /// other datablocks: "material", "light"...
    kind: Option<String>,
    /// name of that datablock
    name: Option<String>,
    /// only curves with this path; * is allowed
    path: Option<String>,
    /// how far the new curve may be from the old one, in the unit of the property (default 0.01)
    error: Option<f32>,
    /// instead of `error`: share of keys to keep, 0..1
    keep: Option<f32>,
}
fn decimate_op(s: &mut Session, p: DecimateKeys) -> Result<Value> {
    each(s, p.objects, p.kind, p.name, p.path, |c| decimate(c, &[], p.error.unwrap_or(0.01).max(0.0), p.keep))
}
/// Write curves with their modifiers (cycles, noise, steps) out as plain keys.
#[derive(Deserialize, JsonSchema)]
struct BakeKeys {
    /// objects (default: the selection)
    objects: Option<Names>,
    /// other datablocks: "material", "light"...
    kind: Option<String>,
    /// name of that datablock
    name: Option<String>,
    /// only curves with this path; * is allowed
    path: Option<String>,
    /// default: start of the scene
    frame_start: Option<f32>,
    /// default: end of the scene
    frame_end: Option<f32>,
    /// frames from key to key (default 1)
    step: Option<f32>,
}
fn bake_op(s: &mut Session, p: BakeKeys) -> Result<Value> {
    let (a, b) = (p.frame_start.unwrap_or(s.doc.scene.frame_start as f32), p.frame_end.unwrap_or(s.doc.scene.frame_end as f32));
    let step = p.step.unwrap_or(1.0);
    if b < a || step < 0.01 || (b - a) / step > 1e6 {
        return Err(Error::invalid("frame_end must be after frame_start and step at least 0.01"));
    }
    each(s, p.objects, p.kind, p.name, p.path, |c| {
        bake(c, a, b, step);
        c.keyframes.len()
    })
}

pub(crate) fn register(r: &mut Registry) {
    // names that anim.rs has taken by now stay its own
    if r.get("anim.smooth").is_err() {
        r.op("anim.smooth", smooth_op);
    }
    if r.get("anim.clean").is_err() {
        r.op("anim.clean", clean_op);
    }
    if r.get("anim.decimate").is_err() {
        r.op("anim.decimate", decimate_op);
    }
    r.op("anim.bake_curves", bake_op);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wave(step: usize) -> FCurve {
        let mut c = FCurve::new("location", 2);
        (0..=120).step_by(step).for_each(|f| _ = c.insert(f as f32, (f as f32 * 0.1).sin() * 2.0, Interpolation::Bezier));
        c.update_handles();
        c
    }
    fn off(a: &FCurve, b: &FCurve) -> f32 {
        (0..=480).map(|i| i as f32 / 4.0).map(|t| (a.eval(t) - b.eval(t)).abs()).fold(0.0, f32::max)
    }
    #[test]
    fn decimate_keeps_the_shape() {
        let old = wave(1);
        let mut c = old.clone();
        let gone = decimate(&mut c, &[], 0.02, None);
        assert!(gone > 100, "{gone}");
        assert!(off(&old, &c) < 0.03, "{}", off(&old, &c));
        // a share of the keys
        let mut c = old.clone();
        decimate(&mut c, &[], 0.0, Some(0.25));
        assert!((28..=34).contains(&c.keyframes.len()), "{}", c.keyframes.len());
        assert!(off(&old, &c) < 0.01, "{}", off(&old, &c));
        // only what was chosen
        let mut c = old.clone();
        let on: Vec<bool> = (0..121).map(|i| i < 60).collect();
        decimate(&mut c, &on, 0.02, None);
        assert!(c.keyframes.iter().filter(|k| k.frame >= 60.0).count() == 61);
    }
    #[test]
    fn clean_smooth_bake() {
        let mut c = FCurve::new("location", 0);
        for (f, v) in [(0, 1.0), (10, 1.0), (20, 1.0), (30, 5.0), (40, 5.0), (50, 5.0)] {
            c.insert(f as f32, v, Interpolation::Bezier);
        }
        c.update_handles();
        let old = c.clone();
        assert_eq!(clean(&mut c, &[], 1e-3), 3);
        assert_eq!(c.keyframes.iter().map(|k| k.frame).collect::<Vec<_>>(), [0.0, 20.0, 30.0]);
        assert!(off(&old, &c) < 1e-4);
        let mut c = wave(4);
        c.keyframes[10].value += 1.0;
        let (a, b) = (c.keyframes[10].value, c.keyframes[20].value);
        smooth(&mut c, &(0..31).map(|i| i == 10).collect::<Vec<_>>(), 1.0, 1);
        assert!(c.keyframes[10].value < a && c.keyframes[20].value == b);
        let mut c = wave(8);
        c.modifiers.push(FModifier::Noise { strength: 0.5, scale: 3.0, phase: 0.0, offset: 0.0 });
        let old = c.clone();
        bake(&mut c, 0.0, 120.0, 1.0);
        assert!(c.keyframes.len() == 121 && c.modifiers.is_empty());
        assert!((0..=120).all(|f| (old.eval(f as f32) - c.eval(f as f32)).abs() < 1e-5));
    }
    #[test]
    fn as_operators() {
        let mut s = Session::new();
        for f in 0..=100 {
            s.doc.key(Kind::Object, "Cube", "location", f as f32, &[f as f32 * 0.1, 0.0, (f as f32 * 0.2).sin()], Interpolation::Bezier).unwrap();
        }
        let r = s.call("anim.decimate", json!({ "objects": "Cube", "error": 0.01 })).unwrap().result;
        assert_eq!(r["curves"], 3);
        assert!(r["keys"].as_u64().unwrap() < 60, "{r}");
        assert!(s.call("anim.smooth", json!({ "objects": "Cube", "path": "scale" })).is_err());
        s.call("anim.bake_curves", json!({ "objects": "Cube", "path": "location", "frame_start": 0, "frame_end": 20, "step": 5 })).unwrap();
    }
}
