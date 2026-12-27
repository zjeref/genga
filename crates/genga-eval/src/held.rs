//! "On twos": a drawn figure stands still for some pictures while the camera and the place move on in every one.
//!
//! [`Evaluator::eval`] is how things really move, for everything that measures and edits.
//! [`Evaluator::picture`] is what the film shows.

use crate::{Evaluator, Quality};
use genga_core::*;
use std::{collections::HashMap, sync::Arc};

/// The frame whose drawing the figures show at `frame`. After a cut there is always a new one.
pub fn drawing(scene: &Scene, frame: f32) -> f32 {
    if scene.figures_every < 2 {
        return frame;
    }
    let cut = scene.markers.iter().filter(|m| m.camera.is_some() && m.frame <= frame + 1e-3).map(|m| m.frame).fold(f32::NEG_INFINITY, f32::max);
    let start = if cut.is_finite() { cut } else { scene.frame_start as f32 };
    let step = scene.figures_every as f32;
    ((frame - start) / step + 1e-3).floor() * step + start
}

/// Pictures made lately: what they were asked for, and what they were put together from.
pub(crate) type Shown = Vec<([f32; 2], [Arc<EvalScene>; 2], Arc<EvalScene>)>;

/// A figure that stands farther from its true place than this, in shares of the picture width, is worth a thought.
const NEAR: f32 = 0.002;

impl Evaluator {
    /// What the film shows at `frame`: with [`Scene::figures_every`] figures, their hair, clothes and what they
    /// hold keep their last drawing. Where the camera goes along with somebody, the held drawing goes along with
    /// the camera; otherwise it stays where it is. `moment` is the time of the camera and the place: the same
    /// as `frame`, except for motion blur, which held figures do not have.
    pub fn picture(&mut self, doc: &Doc, frame: f32, moment: f32, quality: Quality) -> Arc<EvalScene> {
        let at = drawing(&doc.scene, frame);
        if doc.scene.figures_every < 2 || (at == frame && moment == frame) {
            return self.eval(doc, moment, quality);
        }
        let held = self.eval(doc, at, quality);
        let now = self.eval(doc, moment, quality);
        if let Some(s) = self.shown.iter().find(|s| s.0 == [frame, moment] && Arc::ptr_eq(&s.1[0], &held) && Arc::ptr_eq(&s.1[1], &now)) {
            return s.2.clone();
        }
        let things: Vec<&str> = doc.objects.iter().filter(|(_, o)| o.constraints.iter().any(|c| matches!(c.kind, ConstraintKind::ChildOf { .. } | ConstraintKind::CopyTransforms { .. }))).map(|x| &**x.0).collect();
        let hands = if things.is_empty() { vec![] } else { self.range(doc, &things, &[at]).unwrap_or_default() };
        let whose = figures(doc, &things.iter().zip(&hands).filter_map(|(n, s)| Some((n.to_string(), s.first()?.object.clone()))).collect());
        let made = if whose.is_empty() || Arc::ptr_eq(&held, &now) {
            now.clone()
        } else {
            // how the camera and the figures go on is seen one frame after the drawing
            let next = if moment == at + 1.0 { now.clone() } else { self.eval(doc, at + 1.0, quality) };
            let mut ways: HashMap<&str, Affine3A> = HashMap::new();
            for f in whose.values() {
                ways.entry(f).or_insert_with(|| way(f, &held, &next, &now, frame - at));
            }
            Arc::new(put_together(&held, &now, &whose, &ways))
        };
        if self.shown.len() >= 8 { self.shown.remove(0); }
        self.shown.push(([frame, moment], [held, now], made.clone()));
        made
    }
}

/// Object -> the figure it belongs to: characters, what hangs on them or is in their hands; and cloth.
/// `hands`: things that can be carried, as they are at that frame.
fn figures(doc: &Doc, hands: &HashMap<String, Arc<Object>>) -> HashMap<String, String> {
    let mut whose: HashMap<String, String> = HashMap::new();
    let bones: Vec<&String> = doc.objects.iter().filter(|(_, o)| matches!(o.data, ObjectData::Armature(_))).map(|x| x.0).collect();
    let cloth: Vec<&String> = doc.objects.iter().filter(|(_, o)| o.modifiers.iter().any(|m| matches!(m.kind, ModifierKind::Cloth(_)))).map(|x| x.0).collect();
    let above = |n: &str, p: &str| { let (mut n, mut left) = (n, 100); while let Some(q) = doc.objects.get(n).and_then(|o| o.parent.as_deref()) { if q == p { return true } if left == 0 { break } (n, left) = (q, left - 1); } false };
    // a skeleton inside of another one, as a bag has, goes with the outer one
    for n in bones.iter().filter(|n| !bones.iter().any(|p| above(n, p))) {
        for d in doc.with_descendants(n) { whose.entry(d).or_insert_with(|| n.to_string()); }
    }
    loop {
        let mut more = vec![];
        for (n, o) in doc.objects.iter().filter(|x| !whose.contains_key(x.0)) {
            let worn = o.modifiers.iter().find_map(|m| match &m.kind { ModifierKind::Armature { object: Some(a), .. } => whose.get(a), _ => None });
            // held in a hand, at this moment
            let carried = || hands.get(n).and_then(|o| o.constraints.iter().filter(|c| !c.mute && c.influence > 0.5).find_map(|c| match &c.kind {
                ConstraintKind::ChildOf { target: Some(t), .. } | ConstraintKind::CopyTransforms { target: Some(t), .. } => whose.get(t),
                _ => None,
            }));
            if let Some(f) = worn.or_else(carried) { more.push((n.clone(), f.clone())) }
        }
        if more.is_empty() { break }
        for (n, f) in more { for d in doc.with_descendants(&n) { whose.entry(d).or_insert_with(|| f.clone()); } }
    }
    for n in cloth { whose.entry(n.clone()).or_insert_with(|| n.clone()); }
    whose
}

/// Where a figure is, as a point of its body that does not swing: the middle of its joints.
fn middle(e: &EvalScene, n: &str) -> Option<Vec3> {
    let o = e.objects.get(n)?;
    if o.bones.is_empty() { let b = e.bounds_of(n); return (!b.is_empty()).then(|| b.center()) }
    let sum: Vec3A = o.bones.iter().map(|b| b.translation).sum();
    Some(o.matrix_world.transform_point3a(sum / o.bones.len() as f32).into())
}
/// Position in the picture in shares of its width, from the middle.
fn seen(c: &EvalCamera, p: Vec3) -> Option<Vec2> {
    let q = c.project(p, 1600, 900);
    (q.z > 0.0).then(|| vec2(q.x - 0.5, (q.y - 0.5) * 0.5625))
}

/// How a figure drawn at `held` is moved for the picture `now`, which is `late` frames later.
fn way(f: &str, held: &EvalScene, next: &EvalScene, now: &EvalScene, late: f32) -> Affine3A {
    let stay = Affine3A::IDENTITY;
    let (Some(a), Some(b), Some(c)) = (&held.camera, &next.camera, &now.camera) else { return stay };
    if a.object != b.object || a.object != c.object { return stay }
    let (Some(p), Some(q)) = (middle(held, f), middle(next, f)) else { return stay };
    let (Some(was), Some(left), Some(truly), Some(slid)) = (seen(a, p), seen(b, p), seen(b, q), seen(c, p)) else { return stay };
    // which of the two is nearer to where the figure really goes?
    if was.distance(truly) + NEAR >= left.distance(truly) { return stay }
    // a run is not smooth: the held drawing shakes, the more the faster the place slides behind it
    let slide = was.distance(slid);
    let shake = if late > 0.0 && slide > 0.008 { (slide * 0.15).min(0.006) } else { 0.0 };
    let seed = (held.frame * 7.0 + late * 3.0) as i32 as u32;
    let turn = (seed.wrapping_mul(2654435761) >> 8) as f32 * (std::f32::consts::TAU / (1u32 << 24) as f32);
    let deep = a.view().transform_point3(p).z.abs();
    let wide = 2.0 * a.camera.half_extent(1600, 900).x * if a.camera.kind == CameraKind::Ortho { 1.0 } else { deep };
    let shift = Affine3A::from_translation(vec3(turn.cos(), turn.sin(), 0.0) * shake * wide);
    let rigid = |c: &EvalCamera| { let (_, r, t) = c.transform.to_scale_rotation_translation(); Affine3A::from_rotation_translation(r, t) };
    rigid(c) * shift * rigid(a).inverse()
}

fn put_together(held: &EvalScene, now: &EvalScene, whose: &HashMap<String, String>, ways: &HashMap<&str, Affine3A>) -> EvalScene {
    let moved = |object: &str| whose.get(object).map(|f| ways[&**f]);
    let mut out = now.clone();
    let mut drawn: IndexMap<&str, Vec<&EvalInstance>> = IndexMap::new();
    for i in held.instances.iter().filter(|i| whose.contains_key(&*i.object)) { drawn.entry(&*i.object).or_default().push(i); }
    let still = |i: &EvalInstance, m: Affine3A| { let t = m * i.transform; EvalInstance { transform: t, prev_transform: t, prev_mesh: None, ..i.clone() } };
    out.instances.clear();
    let mut others: std::collections::HashSet<&str> = Default::default();
    for i in &now.instances {
        match moved(&i.object) {
            Some(m) => out.instances.extend(drawn.shift_remove(&*i.object).into_iter().flatten().map(|i| still(i, m))),
            None => { others.extend(i.materials.iter().flatten().map(|m| &**m)); out.instances.push(i.clone()) }
        }
    }
    for (n, v) in drawn { let m = moved(n).unwrap(); out.instances.extend(v.into_iter().map(|i| still(i, m))); }
    for l in &mut out.lights {
        if let (Some(m), Some(h)) = (moved(&l.object), held.lights.iter().find(|h| h.object == l.object)) { *l = EvalLight { transform: m * h.transform, ..h.clone() } }
    }
    for (n, o) in &mut out.objects {
        if let (Some(m), Some(h)) = (moved(n), held.objects.get(n)) { *o = EvalObject { matrix_world: m * h.matrix_world, ..h.clone() } }
    }
    // a blush or a tear that is animated in the material belongs to the drawing
    for (n, m) in &held.materials { if !others.contains(&**n) { out.materials.insert(n.clone(), m.clone()); } }
    out
}
