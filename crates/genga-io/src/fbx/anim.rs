//! Animation stacks: curves with Bezier tangents, played back at any time.

use super::*;

#[derive(Clone, Copy, Debug)]
enum Way {
    Hold,
    /// jump to the next value right away
    Next,
    Line,
    /// slopes per second at both ends, and how far the handles reach
    Smooth { out: f32, arrive: f32, reach: [f32; 2] },
}
struct Curve {
    /// seconds
    times: Vec<f64>,
    values: Vec<f32>,
    ways: Vec<Way>,
    /// what happens before the first and after the last key
    beyond: [Beyond; 2],
    /// how often it repeats there; -1 = forever
    rounds: [i64; 2],
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Beyond {
    #[default]
    Hold,
    Repeat,
    /// repeat, each round starting where the last one ended
    Offset,
    Mirror,
    Slope,
}
impl Curve {
    fn read(s: &Scene, r: &Record) -> Result<Curve> {
        let t = s.tree;
        let mut times: Vec<f64> = t.longs(r.child("KeyTime"))?.iter().map(|t| *t as f64 / s.clock).collect();
        let mut values = t.floats(r.child("KeyValueFloat"))?;
        let n = times.len().min(values.len());
        times.truncate(n);
        values.truncate(n);
        if n == 0 || values.iter().any(|v| !v.is_finite()) || times.windows(2).any(|w| w[1] < w[0]) {
            return Err(Error::invalid("an animation curve makes no sense; left out"));
        }
        let (flags, data, repeat) = (t.ints(r.child("KeyAttrFlags"))?, t.bits(r.child("KeyAttrDataFloat"))?, t.ints(r.child("KeyAttrRefCount"))?);
        let mut ways = Vec::with_capacity(n);
        for (k, f) in flags.iter().enumerate() {
            let d: [f32; 4] = data.get(k * 4..k * 4 + 4).map_or([0.0; 4], |d| d.try_into().unwrap());
            for _ in 0..repeat.get(k).copied().unwrap_or(1).max(0) as usize {
                if ways.len() == n {
                    break;
                }
                let i = ways.len();
                ways.push(match f {
                    f if f & 2 != 0 => if f & 0x100 != 0 { Way::Next } else { Way::Hold },
                    f if f & 4 != 0 => Way::Line,
                    f => {
                        let (mut out, mut arrive) = (d[0], d[1]);
                        if f & 0x200 != 0 {
                            // tension, continuity, bias
                            out = kochanek(&times, &values, i, d, false);
                            arrive = kochanek(&times, &values, i + 1, d, true);
                        }
                        let packed = d[2].to_bits();
                        let reach = |on: i32, v: u32| if f & on != 0 { (v & 0xffff) as f32 / 9999.0 } else { 1.0 / 3.0 };
                        let clean = |v: f32| if v.is_finite() { v } else { 0.0 };
                        Way::Smooth { out: clean(out), arrive: clean(arrive), reach: [reach(0x0100_0000, packed), reach(0x0200_0000, packed >> 16)] }
                    }
                });
            }
        }
        ways.resize(n, Way::Line);
        let beyond = ["Pre-Extrapolation", "Post-Extrapolation"].map(|n| {
            let Some(e) = r.child(n) else { return (Beyond::Hold, -1) };
            // a letter, or its number in binary files
            let kind = e.child("Type").map_or(0, |t| t.raw(0).and_then(|b| b.first()).map_or(t.int(0).unwrap_or(0), |b| *b as i64));
            let kind = match kind as u8 {
                b'R' => Beyond::Repeat,
                b'A' => Beyond::Offset,
                b'M' => Beyond::Mirror,
                b'K' => Beyond::Slope,
                _ => Beyond::Hold,
            };
            (kind, e.child("Repetition").and_then(|t| t.int(0)).unwrap_or(-1))
        });
        Ok(Curve { times, values, ways, rounds: beyond.map(|b| b.1), beyond: beyond.map(|b| b.0) })
    }
    fn at(&self, t: f64) -> f32 {
        let (first, last) = (self.times[0], self.times[self.times.len() - 1]);
        let (late, off) = (t > last, if t > last { t - last } else { first - t });
        let side = late as usize;
        let long = last - first;
        if off <= 0.0 || self.beyond[side] == Beyond::Hold || long <= 1e-9 {
            return self.inside(t);
        }
        if self.beyond[side] == Beyond::Slope {
            let (edge, step) = (if late { last } else { first }, 1e-3f64.min(long * 0.01));
            let inner = if late { last - step } else { first + step };
            let v = self.inside(edge);
            return v + (v - self.inside(inner)) * (off / step) as f32;
        }
        let (mut round, mut rest) = ((off / long).floor(), off % long);
        if self.rounds[side] >= 0 && round >= self.rounds[side] as f64 {
            (round, rest) = ((self.rounds[side] - 1).max(-1) as f64, long);
        }
        // how far into the round, seen from the near edge of the keys
        let from_start = if late { rest } else { long - rest };
        let back = self.beyond[side] == Beyond::Mirror && round as i64 % 2 == 0;
        let v = self.inside(first + if back { long - from_start } else { from_start });
        let step = self.values[self.values.len() - 1] - self.values[0];
        match self.beyond[side] {
            Beyond::Offset => v + step * (round as f32 + 1.0) * if late { 1.0 } else { -1.0 },
            _ => v,
        }
    }
    fn inside(&self, t: f64) -> f32 {
        let i = self.times.partition_point(|x| *x <= t);
        if i == 0 {
            return self.values[0];
        }
        if i == self.times.len() {
            return self.values[i - 1];
        }
        let (a, b) = (self.values[i - 1], self.values[i]);
        let d = self.times[i] - self.times[i - 1];
        let u = ((t - self.times[i - 1]) / d.max(1e-12)) as f32;
        match self.ways[i - 1] {
            Way::Hold => a,
            Way::Next => b,
            Way::Line => a + (b - a) * u,
            Way::Smooth { out, arrive, reach: [r0, r1] } => {
                let d = d as f32;
                // time runs along a Bezier curve too when the handles are not a third long
                let mut s = u;
                if (r0 - 1.0 / 3.0).abs() > 1e-4 || (r1 - 1.0 / 3.0).abs() > 1e-4 {
                    let x = |s: f32| 3.0 * (1.0 - s) * (1.0 - s) * s * r0 + 3.0 * (1.0 - s) * s * s * (1.0 - r1) + s * s * s;
                    let (mut lo, mut hi) = (0.0, 1.0);
                    for _ in 0..24 {
                        s = (lo + hi) * 0.5;
                        if x(s) < u { lo = s } else { hi = s }
                    }
                }
                let (h0, h1) = (a + out * d * r0, b - arrive * d * r1);
                let v = 1.0 - s;
                v * v * v * a + 3.0 * v * v * s * h0 + 3.0 * v * s * s * h1 + s * s * s * b
            }
        }
    }
}
fn kochanek(t: &[f64], v: &[f32], i: usize, d: [f32; 4], arrive: bool) -> f32 {
    let Some(here) = v.get(i) else { return 0.0 };
    let before = i.checked_sub(1).map(|j| (v[j], (t[i] - t[j]) as f32));
    let after = v.get(i + 1).map(|n| (*n, (t[i + 1] - t[i]) as f32));
    let (tension, continuity, bias) = (d[0], d[1], d[2]);
    let slope = |a: f32, b: f32, d: f32| if d > 1e-9 { (b - a) / d } else { 0.0 };
    let (a, b) = (before.map(|(p, d)| slope(p, *here, d)), after.map(|(n, d)| slope(*here, n, d)));
    let (a, b) = (a.or(b).unwrap_or(0.0), b.or(a).unwrap_or(0.0));
    let c = if arrive { -continuity } else { continuity };
    (1.0 - tension) * ((1.0 + bias) * (1.0 + c) * a + (1.0 - bias) * (1.0 - c) * b) * 0.5
}

/// What moves one property: a curve or a fixed value for each axis.
struct Channel {
    axes: [(Option<Curve>, f64); 3],
    layer: Rc,
}
type Rc = std::sync::Arc<Layer>;
/// How a layer goes over the ones below it.
struct Layer {
    additive: bool,
    /// percent
    weight: (Option<Curve>, f64),
    /// rotations are added as angles, not one turn after the other
    angles: bool,
    /// scales are added, not multiplied
    sums: bool,
}
impl Layer {
    fn weight(&self, t: f64) -> f64 {
        (self.weight.0.as_ref().map_or(self.weight.1, |c| c.at(t) as f64) * 0.01).clamp(0.0, 1.0)
    }
}
impl Channel {
    fn at(&self, t: f64) -> DVec3 {
        DVec3::from_array(std::array::from_fn(|k| self.axes[k].0.as_ref().map_or(self.axes[k].1, |c| c.at(t) as f64)))
    }
}
#[derive(Default)]
struct Moves {
    t: Vec<Channel>,
    r: Vec<Channel>,
    s: Vec<Channel>,
}

fn scale(m: &Moves, still: DVec3, t: f64) -> DVec3 {
    m.s.iter().fold(still, |v, c| {
        let w = c.layer.weight(t);
        match (c.layer.additive, c.layer.sums) {
            (false, _) => v.lerp(c.at(t), w),
            (true, true) => v + (c.at(t) - DVec3::ONE) * w,
            (true, false) => v * DVec3::ONE.lerp(c.at(t), w),
        }
    })
}

/// One clip per animation stack.
pub fn clips(s: &Scene, node_of: &HashMap<i64, usize>, pivots: &[Pivot], channels: &HashMap<i64, Vec<Target>>, warnings: &mut Vec<String>) -> Vec<Clip<'static>> {
    let mut out = vec![];
    let stacks: Vec<(i64, &Item)> = s.items.iter().filter(|(_, i)| i.rec.name == "AnimationStack").map(|(k, i)| (*k, i)).collect();
    for (id, stack) in stacks {
        let mut span = (f64::INFINITY, f64::NEG_INFINITY);
        let mut moves: IndexMap<usize, Moves> = IndexMap::new();
        let mut weights: Vec<(usize, String, Vec<(f32, f32)>)> = vec![];
        for (n, (layer, l)) in s.under(id, "AnimationLayer").enumerate() {
            if s.number(l.rec, "Mute").is_some_and(|m| m != 0.0) {
                continue;
            }
            // 0 adds to the layers below, 1 and 2 go over them
            let set = |n: &str| s.number(l.rec, n).unwrap_or(0.0);
            let weight = s.under(layer, "AnimationCurveNode").filter(|(_, c)| c.name == "Weight").find_map(|(w, _)| s.under(w, "AnimationCurve").find_map(|c| Curve::read(s, c.1.rec).ok()));
            let rules = Rc::new(Layer { additive: n > 0 && set("BlendMode") == 0.0, weight: if n == 0 { (None, 100.0) } else { (weight, s.number(l.rec, "Weight").unwrap_or(100.0)) }, angles: set("RotationAccumulationMode") == 1.0, sums: set("ScaleAccumulationMode") == 1.0 });
            for (node, c) in s.under(layer, "AnimationCurveNode") {
                let mut axes: [(Option<Curve>, f64); 3] = [(None, 0.0), (None, 0.0), (None, 0.0)];
                for (k, a) in ["d|X", "d|Y", "d|Z"].iter().enumerate() {
                    axes[k].1 = s.number(c.rec, a).unwrap_or(0.0);
                }
                let mut single = None;
                for (curve, prop) in s.below.get(&node).into_iter().flatten() {
                    let Some(item) = s.items.get(curve).filter(|i| i.rec.name == "AnimationCurve") else { continue };
                    let read = match Curve::read(s, item.rec) {
                        Ok(c) => c,
                        Err(e) => {
                            if !warnings.contains(&e.to_string()) {
                                warnings.push(e.to_string());
                            }
                            continue;
                        }
                    };
                    span = (span.0.min(read.times[0]), span.1.max(*read.times.last().unwrap()));
                    match &**prop {
                        "d|X" => axes[0].0 = Some(read),
                        "d|Y" => axes[1].0 = Some(read),
                        "d|Z" => axes[2].0 = Some(read),
                        _ => single = Some(read),
                    }
                }
                for (target, prop) in s.above.get(&node).into_iter().flatten() {
                    if let Some(n) = node_of.get(target) {
                        if axes.iter().all(|a| a.0.is_none()) {
                            continue;
                        }
                        let m = moves.entry(*n).or_default();
                        let to = match &**prop {
                            "Lcl Translation" => &mut m.t,
                            "Lcl Rotation" => &mut m.r,
                            "Lcl Scaling" => &mut m.s,
                            _ => continue,
                        };
                        to.push(Channel { axes: std::mem::replace(&mut axes, [(None, 0.0), (None, 0.0), (None, 0.0)]), layer: rules.clone() });
                    } else if let Some(shapes) = channels.get(target) {
                        let Some(c) = &single else { continue };
                        // shape keys are in percent; curved stretches are followed closely
                        let mut keys: Vec<(f32, f32)> = vec![];
                        for i in 0..c.times.len() {
                            let many = shapes.iter().any(|t| t.steps.len() > 1);
                            let steps = match c.ways.get(i).filter(|_| i + 1 < c.times.len()) {
                                Some(Way::Smooth { .. }) => ((c.times[i + 1] - c.times[i]) * 30.0).ceil().clamp(1.0, 10_000.0) as usize,
                                Some(Way::Line) if many => ((c.times[i + 1] - c.times[i]) * 30.0).ceil().clamp(1.0, 10_000.0) as usize,
                                _ => 1,
                            };
                            for k in 0..steps {
                                let t = c.times[i] + (c.times.get(i + 1).unwrap_or(&c.times[i]) - c.times[i]) * k as f64 / steps as f64;
                                keys.push((t as f32, c.at(t)));
                            }
                            if let (Some(Way::Hold), Some(next)) = (c.ways.get(i), c.times.get(i + 1)) {
                                keys.push((*next as f32 - 1e-3, c.values[i]));
                            }
                        }
                        weights.extend(shapes.iter().map(|x| (x.shape, x.key.clone(), keys.iter().map(|k| (k.0, x.weight(k.1))).collect())));
                    }
                }
            }
        }
        if !span.0.is_finite() {
            continue;
        }
        let ticks = |n: &str| s.property(stack.rec, n).and_then(|p| p.int(4)).map(|t| t as f64 / s.clock);
        let (start, stop) = match (ticks("LocalStart"), ticks("LocalStop")) {
            (Some(a), Some(b)) if b > a => (a, b),
            _ => span,
        };
        let nodes: Vec<usize> = moves.keys().copied().collect();
        // where the scale of the parent, which some nodes do not take over, comes from
        let above: Vec<Option<(DVec3, Option<usize>)>> = nodes.iter().map(|n| pivots[*n].unscaled.map(|p| (pivots[p].s, moves.get_index_of(&p)))).collect();
        let moving: Vec<(Moves, Pivot)> = moves.into_iter().map(|(n, m)| (m, pivots[n].clone())).collect();
        let at = move |k: usize, t: f32| {
            let (m, p) = &moving[k];
            let t = t as f64;
            let place = m.t.iter().fold(p.t, |v, c| {
                let w = c.layer.weight(t);
                if c.layer.additive { v + c.at(t) * w } else { v.lerp(c.at(t), w) }
            });
            let size = scale(m, p.s, t);
            let above = above[k].map(|(s, from)| from.map_or(s, |n| scale(&moving[n].0, s, t)));
            // angles as long as they can be, so that a turn of 720 degrees stays one
            let (mut angles, mut q) = (p.r, None);
            for c in &m.r {
                let (w, v) = (c.layer.weight(t), c.at(t));
                if !c.layer.additive && w >= 1.0 {
                    (angles, q) = (v, None);
                } else if c.layer.angles && q.is_none() {
                    angles = if c.layer.additive { angles + v * w } else { angles.lerp(v, w) };
                } else {
                    let (below, over) = (q.unwrap_or(turned(angles, p.order)), turned(v, p.order));
                    q = Some(if c.layer.additive { below * DQuat::IDENTITY.slerp(over, w) } else { below.slerp(over, w) });
                }
            }
            p.matrix(place, q.unwrap_or_else(|| turned(angles, p.order)), size, above)
        };
        out.push(Clip { name: stack.name.clone(), start: start as f32, end: stop as f32, nodes, at: Box::new(at), weights });
    }
    out
}
