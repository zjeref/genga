//! Motion: every clip is played by the evaluator, so that constraints, drivers and physics are in
//! it, and what is left after dropping needless keys is written.

use super::{export::{Export, Out, Source, TO_FILE, split}, *};
use genga_eval::Sample;
use rayon::prelude::*;

/// A clip is either the muted NLA tracks of one name (how files with several clips are kept), or
/// what the scene itself plays.
pub struct Clip {
    pub name: String,
    pub own: bool,
}
/// Longest clip, in keys.
const MOST: usize = 200_000;

/// Actions that muted tracks hold.
fn kept(a: &AnimData) -> impl Iterator<Item = &str> {
    a.nla_tracks.iter().filter(|t| t.mute).flat_map(|t| &t.strips).map(|s| &*s.action)
}
fn plays(a: &AnimData) -> bool {
    a.action.as_ref().is_some_and(|n| !kept(a).any(|k| k == n)) || a.nla_tracks.iter().any(|t| !t.mute && t.strips.iter().any(|s| !s.mute))
}
/// Things that move without keys.
fn alive(doc: &Doc, o: &Object) -> bool {
    let springs = matches!(&o.data, ObjectData::Armature(a) if doc.armatures.get(a).is_some_and(|a| !a.springs.is_empty()));
    springs || !o.animation.drivers.is_empty() || !o.constraints.is_empty() || o.pose.bones.values().any(|b| !b.constraints.is_empty()) || o.rigid_body.as_ref().is_some_and(|b| b.kind == RigidBodyKind::Active)
}
/// The clips of a scene, those of its own last.
pub fn clips(doc: &Doc) -> Vec<Clip> {
    let mut names: IndexSet<String> = IndexSet::new();
    for o in doc.objects.values() {
        names.extend(o.animation.nla_tracks.iter().filter(|t| t.mute && !t.strips.is_empty()).map(|t| t.name.clone()));
    }
    let own = doc.objects.values().any(|o| plays(&o.animation)) || (names.is_empty() && doc.objects.values().any(|o| alive(doc, o)));
    let mut out: Vec<Clip> = names.iter().map(|n| Clip { name: n.clone(), own: false }).collect();
    if own {
        let actions: IndexSet<&String> = doc.objects.values().filter(|o| plays(&o.animation)).filter_map(|o| o.animation.action.as_ref()).collect();
        let name = match actions.len() {
            1 => actions[0].clone(),
            _ if !doc.scene.name.is_empty() && doc.scene.name != "Scene" => doc.scene.name.clone(),
            _ => "Animation".into(),
        };
        out.push(Clip { name: unique_name(&name, |n| names.contains(n)), own: true });
    }
    out
}
/// The scene without any motion.
pub fn quiet(doc: &Doc) -> Doc {
    let mut d = doc.clone();
    for o in d.objects.values_mut().filter(|o| o.animation.action.is_some() || !o.animation.nla_tracks.is_empty()) {
        let a = &mut Arc::make_mut(o).animation;
        a.action = None;
        a.nla_tracks.clear();
    }
    export_vrm::still_hair(&mut d);
    d
}
/// The scene playing nothing but one of its clips.
pub fn only(doc: &Doc, name: &str) -> Doc {
    let mut d = doc.clone();
    for o in d.objects.values_mut().filter(|o| o.animation.action.is_some() || !o.animation.nla_tracks.is_empty()) {
        let a = &mut Arc::make_mut(o).animation;
        a.action = None;
        a.nla_tracks.retain(|t| t.name == name && t.mute);
        a.nla_tracks.iter_mut().for_each(|t| t.mute = false);
    }
    d
}

/// The frames to look at: whole ones, and the keys that lie between them.
fn frames(doc: &Doc, own: bool) -> Vec<f32> {
    let mut keys: Vec<f32> = vec![];
    let mut span = (f32::INFINITY, f32::NEG_INFINITY);
    let mut endless = false;
    let mut look = |name: &str, map: &dyn Fn(f32) -> f32, limits: (f32, f32)| {
        for c in doc.actions.get(name).into_iter().flat_map(|a| &a.fcurves) {
            endless |= !c.modifiers.is_empty() || (c.extrapolation == Extrapolation::Linear && c.keyframes.len() > 1);
            keys.extend(c.keyframes.iter().map(|k| map(k.frame)).filter(|f| f.is_finite() && *f >= limits.0 && *f <= limits.1));
        }
    };
    for o in doc.objects.values() {
        if let Some(a) = &o.animation.action {
            look(a, &|f| f, (f32::NEG_INFINITY, f32::INFINITY));
        }
        for s in o.animation.nla_tracks.iter().filter(|t| !t.mute).flat_map(|t| &t.strips).filter(|s| !s.mute) {
            span = (span.0.min(s.frame_start), span.1.max(s.frame_end));
            let length = (s.action_frame_end - s.action_frame_start) * s.scale;
            for k in 0..(s.repeat.clamp(0.0, 1000.0).ceil() as usize).max(1) {
                let place = |f: f32| {
                    let t = (f - s.action_frame_start) * s.scale;
                    s.frame_start + k as f32 * length + if s.use_reverse { length - t } else { t }
                };
                look(&s.action, &place, (s.frame_start, s.frame_end));
            }
        }
    }
    let s = &doc.scene;
    let (from, to) = if own {
        // the scene's length, but not the empty rest after the last key
        let (from, mut to) = (s.frame_start as f32, s.frame_end as f32);
        let last = keys.iter().copied().fold(span.1, f32::max);
        if !endless && last.is_finite() && !doc.objects.values().any(|o| alive(doc, o)) {
            to = to.min(last);
        }
        (from, to.max(from))
    } else if span.0.is_finite() && span.1.is_finite() {
        span
    } else {
        return vec![];
    };
    let whole = (to - from).floor().clamp(0.0, MOST as f32) as usize;
    let mut f: Vec<f32> = (0..=whole).map(|i| from + i as f32).chain([to]).chain(keys).filter(|f| *f >= from && *f <= to).collect();
    f.sort_by(f32::total_cmp);
    f.dedup_by(|b, a| *b - *a < 1e-3);
    f.truncate(MOST);
    f
}

/// Every clip of a scene: its name, the scene that plays nothing else, and the frames it lasts.
pub fn takes(doc: &Doc) -> Vec<(String, Doc, Vec<f32>)> {
    clips(doc).into_iter().map(|c| {
        let d = if c.own { doc.clone() } else { only(doc, &c.name) };
        let f = frames(&d, c.own);
        (c.name, d, f)
    }).filter(|c| !c.2.is_empty()).collect()
}

/// How strongly each expression shows, after the rules by which one switches off others: the same
/// as when the character is drawn.
pub fn expression_weights(a: &Armature, values: &IndexMap<String, f32>) -> Vec<f32> {
    let raw = a.expressions.iter().map(|(n, e)| {
        let v = values.get(n).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        if e.is_binary { (v > 0.5) as u32 as f32 } else { v }
    });
    let raw: Vec<f32> = raw.collect();
    let group = |n: &str| match n {
        "blink" | "blinkLeft" | "blinkRight" => 1,
        "lookUp" | "lookDown" | "lookLeft" | "lookRight" => 2,
        "aa" | "ih" | "ou" | "ee" | "oh" => 3,
        _ => 0,
    };
    let mut left = [1.0f32; 4];
    for ((n, e), w) in a.expressions.iter().zip(&raw).filter(|(_, w)| **w > 0.0) {
        for (g, o) in [(1, e.override_blink), (2, e.override_look_at), (3, e.override_mouth)] {
            if g != group(n) {
                left[g] -= match o {
                    ExpressionOverride::None => 0.0,
                    ExpressionOverride::Block => 1.0,
                    ExpressionOverride::Blend => *w,
                };
            }
        }
    }
    a.expressions.keys().zip(raw).map(|(n, w)| w * left[group(n)].max(0.0)).collect()
}

/// Keys of one property.
struct Track<const N: usize> {
    times: Vec<f32>,
    values: Vec<[f32; N]>,
    step: bool,
}
/// Drop keys that say nothing new. `mix` blends two keys the way a player does, `off` measures how
/// far apart two values are, `hold` allows keys that jump.
fn thin<const N: usize>(times: &[f32], values: Vec<[f32; N]>, still: [f32; N], tolerance: f32, hold: bool, mix: impl Fn(&[f32; N], &[f32; N], f32) -> [f32; N], off: impl Fn(&[f32; N], &[f32; N]) -> f32) -> Option<Track<N>> {
    let same = |a: &[f32; N], b: &[f32; N]| off(a, b) <= tolerance;
    let last = values.len().checked_sub(1)?;
    if values.iter().all(|v| same(v, &values[0])) {
        return (!same(&values[0], &still)).then(|| Track { times: vec![times[0]], values: vec![values[0]], step: false });
    }
    // held poses, like animation on twos: every value stays for at least two samples
    let mut runs = vec![0];
    for i in 1..values.len() {
        if values[i] != values[i - 1] {
            runs.push(i);
        }
    }
    if hold && runs.windows(2).all(|w| w[1] - w[0] >= 2) {
        // the clip still has to last as long as the scene
        if *runs.last().unwrap() != last {
            runs.push(last);
        }
        return Some(Track { times: runs.iter().map(|i| times[*i]).collect(), values: runs.iter().map(|i| values[*i]).collect(), step: true });
    }
    let mut keep = vec![false; values.len()];
    (keep[0], keep[last]) = (true, true);
    let mut open = vec![(0, last)];
    while let Some((a, b)) = open.pop() {
        let far = (a + 1..b).map(|i| (off(&mix(&values[a], &values[b], (times[i] - times[a]) / (times[b] - times[a])), &values[i]), i)).max_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((d, i)) = far {
            if d > tolerance {
                keep[i] = true;
                open.extend([(a, i), (i, b)]);
            }
        }
    }
    let of = |i: &usize| keep[*i];
    Some(Track { times: (0..=last).filter(of).map(|i| times[i]).collect(), values: (0..=last).filter(of).map(|i| values[i]).collect(), step: false })
}
/// Many programs blend rotations number by number instead of along the arc. With keys less than 15
/// degrees apart that makes no difference.
fn near(t: Track<4>) -> Track<4> {
    if t.step || t.times.len() < 2 {
        return t;
    }
    let mut out = Track { times: vec![t.times[0]], values: vec![t.values[0]], step: false };
    for (time, v) in t.times.windows(2).zip(t.values.windows(2)) {
        let (a, b) = (Quat::from_array(v[0]), Quat::from_array(v[1]));
        let steps = (a.angle_between(b) / 0.25).ceil().max(1.0);
        for k in 1..steps as usize {
            let u = k as f32 / steps;
            out.times.push(time[0] + (time[1] - time[0]) * u);
            out.values.push(a.slerp(b, u).to_array());
        }
        out.times.push(time[1]);
        out.values.push(v[1]);
    }
    out
}
fn lerp<const N: usize>(a: &[f32; N], b: &[f32; N], t: f32) -> [f32; N] {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}
fn apart<const N: usize>(a: &[f32; N], b: &[f32; N]) -> f32 {
    (0..N).fold(0.0, |m, k| f32::max(m, (a[k] - b[k]).abs()))
}

impl Export<'_> {
    /// Values of an object's shape keys together with what the expressions of its character add.
    fn weights_of(&self, name: &str, keys: &[String], rigs: &[(&String, &Arc<Armature>)], at: &dyn Fn(&str) -> Option<Arc<Object>>) -> Vec<f32> {
        let mut w: Vec<f32> = at(name).map_or(vec![0.0; keys.len()], |o| keys.iter().map(|k| o.shape_keys.get(k).copied().unwrap_or(0.0)).collect());
        for (rig, a) in rigs {
            let Some(o) = at(rig) else { continue };
            for (e, x) in a.expressions.values().zip(expression_weights(a, &o.expressions)).filter(|(_, x)| *x > 0.0) {
                for b in e.shape_keys.iter().filter(|b| b.object == name) {
                    if let Some(k) = keys.iter().position(|k| *k == b.shape_key) {
                        w[k] += x * b.weight;
                    }
                }
            }
        }
        w.iter().map(|w| if w.is_finite() { *w } else { 0.0 }).collect()
    }
    /// The characters whose expressions move an object's shape keys.
    fn rigs_of(&self, name: &str) -> Vec<(&String, &Arc<Armature>)> {
        self.doc.objects.iter().filter_map(|(n, o)| {
            let ObjectData::Armature(a) = &o.data else { return None };
            Some((n, self.doc.armatures.get(a).filter(|a| a.expressions.values().any(|e| e.shape_keys.iter().any(|b| b.object == name)))?))
        }).collect()
    }
    pub fn weights_now(&self, name: &str, keys: &[String]) -> Vec<f32> {
        self.weights_of(name, keys, &self.rigs_of(name), &|n| Some(self.samples.get(n)?.object.clone()))
    }

    pub fn animate(&mut self, clips: &[Clip], ev: &mut Evaluator) -> Result<()> {
        if !self.o.animations {
            return Ok(());
        }
        self.left_out(clips);
        for c in clips {
            let doc = if c.own { self.doc.clone() } else { only(self.doc, &c.name) };
            let frames = frames(&doc, c.own);
            if frames.is_empty() {
                continue;
            }
            if frames.len() >= MOST {
                self.warn(format!("animation \"{}\" is too long; it was cut after {MOST} frames", c.name));
            }
            // everything a node depends on
            let mut who: IndexSet<String> = self.nodes.iter().filter_map(|n| match &n.source {
                Source::Object(o) | Source::Bone(o, _) => Some(o.clone()),
                Source::Fixed => None,
            }).collect();
            who.extend(self.morphs.keys().cloned());
            if !self.morphs.is_empty() {
                who.extend(doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|(n, _)| n.clone()));
            }
            let list: Vec<&str> = who.iter().map(|n| &**n).collect();
            let samples = ev.range(&doc, &list, &frames)?;
            let fps = doc.scene.fps.max(1e-3);
            let times: Vec<f32> = frames.iter().map(|f| (f - frames[0]) / fps).collect();
            self.write_clip(c, &times, &who, &samples);
        }
        // a character at rest whose hair could swing is no surprise
        if self.animations.is_empty() && clips.iter().any(|c| !c.own || self.doc.objects.values().any(|o| plays(&o.animation))) {
            self.warn("nothing moves in the animation; none was written".into());
        }
        Ok(())
    }

    fn write_clip(&mut self, c: &Clip, times: &[f32], who: &IndexSet<String>, samples: &[Vec<Sample>]) {
        type Moves = (Option<Track<3>>, Option<Track<4>>, Option<Track<3>>);
        let of = |o: &str| &samples[who.get_index_of(o).expect("asked for")];
        let world = |n: &Out, f: usize| -> Option<Affine3A> {
            let turn = Affine3A::from_mat3(TO_FILE);
            Some(match &n.source {
                Source::Object(o) => turn * of(o)[f].matrix_world * Affine3A::from_mat3(n.post),
                Source::Bone(o, b) => turn * of(o)[f].matrix_world * *of(o)[f].bones.get(*b)?,
                Source::Fixed => return None,
            })
        };
        let nodes = &self.nodes;
        // a node that has no motion of its own goes with its parent
        let place = |mut i: Option<usize>, f: usize| {
            let mut m = Affine3A::IDENTITY;
            while let Some(k) = i {
                let n = &nodes[k];
                if let Some(w) = world(n, f) {
                    return w * m;
                }
                m = Affine3A::from_scale_rotation_translation(n.trs.2, n.trs.1, n.trs.0) * m;
                i = n.parent;
            }
            m
        };
        let moves: Vec<Moves> = nodes.par_iter().map(|n| {
            if n.source == Source::Fixed {
                return (None, None, None);
            }
            let (mut t, mut r, mut s) = (vec![], vec![], vec![]);
            let mut last = n.trs.1;
            for f in 0..times.len() {
                let Some(w) = world(n, f) else { return (None, None, None) };
                let up = place(n.parent, f);
                let local = split(&(up.inverse() * w)).0;
                let q = if last.dot(local.1) < 0.0 { -local.1 } else { local.1 };
                last = q;
                t.push(local.0.to_array());
                r.push(q.to_array());
                s.push(local.2.to_array());
            }
            let size = 1e-5 * t.iter().flatten().fold(1.0f32, |a, b| a.max(b.abs()));
            let arc = |a: &[f32; 4], b: &[f32; 4], u: f32| Quat::from_array(*a).slerp(Quat::from_array(*b), u).to_array();
            // turned halfway round, the same rotation has the other sign
            let far = |a: &[f32; 4], b: &[f32; 4]| apart(a, b).min(apart(a, &b.map(|x| -x)));
            (thin(times, t, n.trs.0.to_array(), size, true, lerp, apart), thin(times, r, n.trs.1.to_array(), 3e-5, true, arc, far).map(near), thin(times, s, n.trs.2.to_array(), 1e-5, true, lerp, apart))
        }).collect();

        let mut out = Channels::default();
        for (i, (t, r, s)) in moves.into_iter().enumerate() {
            for (path, k) in [("translation", t), ("scale", s)] {
                if let Some(k) = k {
                    let (x, y) = (self.bin.times(&k.times), self.bin.floats(&k.values, None, false));
                    out.add(i, path, x, y, k.step);
                }
            }
            if let Some(k) = r {
                let (x, y) = (self.bin.times(&k.times), self.bin.floats(&k.values, None, false));
                out.add(i, "rotation", x, y, k.step);
            }
        }
        // ---- faces
        for (name, (node, keys)) in &self.morphs {
            let rigs = self.rigs_of(name);
            let rows: Vec<Vec<f32>> = (0..times.len()).into_par_iter().map(|f| self.weights_of(name, keys, &rigs, &|n| Some(samples[who.get_index_of(n)?][f].object.clone()))).collect();
            let still = self.weights_now(name, keys);
            // all keys of a face share their times
            let thinned = |hold: bool| -> Vec<Option<Track<1>>> { (0..keys.len()).map(|k| thin(times, rows.iter().map(|r| [r[k]]).collect(), [still[k]], 1e-4, hold, lerp, apart)).collect() };
            let mut tracks = thinned(true);
            if tracks.iter().all(|t| t.is_none()) {
                continue;
            }
            let step = tracks.iter().flatten().all(|t| t.step || t.times.len() == 1);
            if !step && tracks.iter().flatten().any(|t| t.step) {
                tracks = thinned(false);
            }
            let mut at: Vec<u32> = tracks.iter().flatten().flat_map(|t| &t.times).map(|t| t.to_bits()).collect();
            at.sort_unstable();
            at.dedup();
            let used: Vec<usize> = (0..times.len()).filter(|i| at.binary_search(&times[*i].to_bits()).is_ok()).collect();
            let x = self.bin.times(&used.iter().map(|i| times[*i]).collect::<Vec<_>>());
            let y: Vec<[f32; 1]> = used.iter().flat_map(|i| rows[*i].iter().map(|v| [*v])).collect();
            let y = self.bin.floats(&y, None, false);
            out.add(*node, "weights", x, y, step);
        }
        if !out.channels.is_empty() {
            self.animations.push(json!({"name": c.name, "channels": out.channels, "samplers": out.samplers}));
        }
    }

    /// Tell about motion that the file cannot have.
    fn left_out(&mut self, clips: &[Clip]) {
        let doc = self.doc;
        let mut lost: IndexSet<String> = IndexSet::new();
        for n in &self.names {
            let o = &doc.objects[n];
            let a = &o.animation;
            let actions = a.action.iter().chain(a.nla_tracks.iter().flat_map(|t| t.strips.iter().map(|s| &s.action)));
            for c in actions.filter_map(|a| doc.actions.get(a)).flat_map(|a| &a.fcurves) {
                let p = &c.data_path;
                let fine = ["location", "rotation", "scale", "pose", "shape_keys", "expressions", "constraints"].iter().any(|s| p.starts_with(s));
                if !fine {
                    lost.insert(format!("\"{}\" of \"{n}\"", shorten(p)));
                }
            }
            let moving = |k: Kind| o.data.name().and_then(|d| doc.animation(k, d).ok()).is_some_and(|a| !a.is_empty());
            for (k, is) in [(Kind::Camera, matches!(o.data, ObjectData::Camera(_))), (Kind::Light, matches!(o.data, ObjectData::Light(_)))] {
                if is && moving(k) {
                    lost.insert(format!("the settings of \"{n}\""));
                }
            }
        }
        if !lost.is_empty() {
            let some: Vec<&str> = lost.iter().take(5).map(|s| &**s).collect();
            let more = if lost.len() > 5 { format!(" and {} more", lost.len() - 5) } else { String::new() };
            self.warn(format!("glTF animates places, turns, sizes and shape keys only; left out: {}{more}", some.join(", ")));
        }
        // motion that nobody plays
        let mut idle: Vec<&str> = vec![];
        let used: HashSet<&String> = doc.objects.values().flat_map(|o| o.animation.action.iter().chain(o.animation.nla_tracks.iter().flat_map(|t| t.strips.iter().map(|s| &s.action)))).collect();
        for (n, a) in &doc.actions {
            if !used.contains(n) && a.fcurves.iter().any(|c| c.data_path.starts_with("pose.bones") || c.data_path == "location") {
                idle.push(n);
            }
        }
        if !idle.is_empty() && !clips.iter().any(|c| !c.own) {
            self.warn(format!("no object plays the actions {}; to export them as clips, put each on a muted NLA track", idle.iter().take(5).map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(", ")));
        }
    }
}

#[derive(Default)]
struct Channels {
    channels: Vec<Value>,
    samplers: Vec<Value>,
}
impl Channels {
    fn add(&mut self, node: usize, path: &str, input: usize, output: usize, step: bool) {
        self.channels.push(json!({"sampler": self.samplers.len(), "target": {"node": node, "path": path}}));
        self.samplers.push(json!({"input": input, "interpolation": if step { "STEP" } else { "LINEAR" }, "output": output}));
    }
}
