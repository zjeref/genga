//! What actions, NLA strips and F-curves say about one datablock at one frame, and writing that into
//! a copy of the datablock.

use genga_core::props::{Seg, Set};
use genga_core::*;

/// Is anything here that can change with the frame?
pub(crate) fn is_timed(a: &AnimData) -> bool {
    a.action.is_some() || a.nla_tracks.iter().any(|t| !t.mute && t.strips.iter().any(|s| !s.mute))
}

/// "On twos": the frame whose pose is held at `frame`.
pub fn held_frame(step: u32, start: i32, frame: f32) -> f32 {
    if step < 2 {
        return frame;
    }
    let (step, start) = (step as f32, start as f32);
    // the small term keeps 3.0000002 and 2.9999998 on the same drawing
    ((frame - start) / step + 1e-4).floor() * step + start
}

/// All animated values of a datablock at `frame` (already held). `stored` gives what the datablock
/// says without animation: strips that are blended in partly mix with it.
pub(crate) fn sample<'a>(doc: &'a Doc, a: &'a AnimData, frame: f32, stored: &dyn Fn(&str) -> Option<Vec<f32>>) -> Vec<Set<'a>> {
    let action = |name: &str| doc.actions.get(name).map(|a| &**a);
    let curves = |a: &'a Action| a.fcurves.iter().filter(|c| !c.mute && !c.keyframes.is_empty());
    let mut layers: IndexMap<(&str, u32), f32> = IndexMap::new();
    for t in a.nla_tracks.iter().filter(|t| !t.mute) {
        let Some((s, at, influence)) = active_strip(t, frame) else { continue };
        let Some(act) = action(&s.action) else { continue };
        for c in curves(act) {
            if !s.bones.is_empty() && !props::split_bone(&c.data_path).is_some_and(|(b, _)| s.bones.iter().any(|x| x == b)) {
                continue;
            }
            if s.blend_type == NlaBlend::Combine && c.data_path.ends_with("rotation_quaternion") {
                // all four numbers together, once
                if c.array_index == curves(act).filter(|o| o.data_path == c.data_path).map(|o| o.array_index).min().unwrap_or(0) {
                    let get = |i: u32| layers.get(&(&*c.data_path, i)).copied().unwrap_or_else(|| stored(&c.data_path).and_then(|v| v.get(i as usize).copied()).unwrap_or((i == 0) as u32 as f32));
                    let low = Quat::from_xyzw(get(1), get(2), get(3), get(0)).normalize();
                    let v = |i: u32| act.curve(&c.data_path, i).filter(|c| !c.mute).map_or((i == 0) as u32 as f32, |c| c.eval(at));
                    let q = Quat::from_xyzw(v(1), v(2), v(3), v(0));
                    let q = if q.length_squared() > 1e-12 { q.normalize() } else { Quat::IDENTITY };
                    let q = low * if q.w < 0.0 { Quat::IDENTITY.slerp(-q, influence) } else { Quat::IDENTITY.slerp(q, influence) };
                    for (i, x) in [q.w, q.x, q.y, q.z].into_iter().enumerate() {
                        layers.insert((&c.data_path, i as u32), x);
                    }
                }
                continue;
            }
            let v = c.eval(at);
            let key = (&*c.data_path, c.array_index);
            let new = if s.blend_type == NlaBlend::Replace && influence >= 1.0 {
                v
            } else {
                let base = || stored(&c.data_path).and_then(|v| v.get(c.array_index as usize).copied()).unwrap_or(0.0);
                let low = layers.get(&key).copied().unwrap_or_else(base);
                match s.blend_type {
                    NlaBlend::Replace => low + (v - low) * influence,
                    NlaBlend::Add => low + v * influence,
                    NlaBlend::Subtract => low - v * influence,
                    NlaBlend::Multiply => low + (low * v - low) * influence,
                    // relative to the neutral value: 1 for scale, 0 for places and angles, else what is stored
                    NlaBlend::Combine => match c.data_path.rsplit('.').next().unwrap_or("") {
                        "scale" => low * v.max(0.0).powf(influence),
                        "location" | "rotation_euler" | "rotation_axis_angle" => low + v * influence,
                        _ => low + (v - base()) * influence,
                    },
                }
            };
            layers.insert(key, new);
        }
    }
    let top = a.action.as_deref().and_then(action);
    if layers.is_empty() {
        return top.into_iter().flat_map(curves).map(|c| Set { path: &c.data_path, index: c.array_index, value: c.eval(frame) }).collect();
    }
    for c in top.into_iter().flat_map(curves) {
        layers.insert((&c.data_path, c.array_index), c.eval(frame));
    }
    layers.into_iter().map(|((path, index), value)| Set { path, index, value }).collect()
}

/// The strip of a track that plays (or holds) at `frame`, the action frame to read and its weight.
fn active_strip(t: &NlaTrack, frame: f32) -> Option<(&NlaStrip, f32, f32)> {
    let begun = || t.strips.iter().filter(|s| !s.mute && s.frame_start <= frame);
    // on the frame where one strip ends and the next begins, the first one still plays
    let playing = begun().filter(|s| frame <= s.frame_end).min_by(|a, b| a.frame_start.total_cmp(&b.frame_start));
    let s = playing.or_else(|| begun().max_by(|a, b| a.frame_start.total_cmp(&b.frame_start)).filter(|s| s.hold))?;
    let f = frame.min(s.frame_end);
    let into = f - s.frame_start;
    let len = s.action_frame_end - s.action_frame_start;
    let scale = if s.scale.abs() > 1e-4 { s.scale.abs() } else { 1.0 };
    let mut local = into / scale;
    if len > 0.0 {
        // the last frame of the strip shows the end of the clip, not the start of another repeat
        let turns = local / len;
        let n = if f >= s.frame_end && (turns - turns.round()).abs() < 1e-3 { turns.round() - 1.0 } else { turns.floor() };
        local = (local - n.max(0.0) * len).clamp(0.0, len);
    }
    let at = if s.use_reverse != (s.scale < 0.0) { s.action_frame_end - local } else { s.action_frame_start + local };
    let ramp = |d: f32, len: f32| if len > 0.0 { (d / len).clamp(0.0, 1.0) } else { 1.0 };
    let influence = s.influence * ramp(into, s.blend_in) * ramp(s.frame_end - f, s.blend_out);
    (influence > 0.0).then_some((s, at, influence))
}

/// Write animated values into an object. Returns what could not be applied.
pub(crate) fn write_object(o: &mut Object, sets: Vec<Set>) -> Vec<String> {
    // settings of one modifier or constraint: convert only that one through JSON, not the whole object
    let mut parts: Vec<(Part, Vec<Set>)> = vec![];
    let mut rest = vec![];
    for s in sets {
        match Part::of(s.path) {
            Some((p, path)) => {
                let s = Set { path, index: s.index, value: s.value };
                match parts.iter_mut().find(|(q, _)| *q == p) {
                    Some((_, v)) => v.push(s),
                    None => parts.push((p, vec![s])),
                }
            }
            None => rest.push(s),
        }
    }
    let mut bad = props::apply_object(o, &rest);
    for (p, sets) in parts {
        fn put(c: Option<&mut Constraint>, what: &Part, sets: &[Set]) -> Vec<String> {
            let Some(c) = c else { return vec![format!("{} is gone, but still animated", what.label())] };
            match sets {
                [Set { path: "influence", value, .. }] => {
                    c.influence = value.clamp(0.0, 1.0);
                    vec![]
                }
                _ => props::apply(c, Kind::Object, sets),
            }
        }
        bad.extend(match &p {
            Part::Modifier(n) => match o.modifiers.iter_mut().find(|m| m.name == *n) {
                Some(m) => props::apply(m, Kind::Object, &sets),
                None => vec![format!("{} is gone, but still animated", p.label())],
            },
            Part::Constraint(n) => put(o.constraints.iter_mut().find(|c| c.name == *n), &p, &sets),
            Part::BoneConstraint(b, n) => put(o.pose.bones.get_mut(b).and_then(|b| b.constraints.iter_mut().find(|c| c.name == *n)), &p, &sets),
        });
    }
    bad
}
#[derive(PartialEq)]
enum Part {
    Modifier(String),
    Constraint(String),
    BoneConstraint(String, String),
}
impl Part {
    /// `constraints["Track To"].influence` -> (that constraint, "influence")
    fn of(path: &str) -> Option<(Part, &str)> {
        if !(path.starts_with("modifiers[") || path.starts_with("constraints[") || path.contains("].constraints[")) {
            return None;
        }
        let segs = props::parse_path(path).ok()?;
        let tail = path.rsplit_once("].")?.1;
        let n = |s: &str| s.to_string();
        match &segs[..] {
            [Seg::Name(m), Seg::Key(k), Seg::Name(_)] if m == "modifiers" => Some((Part::Modifier(n(k)), tail)),
            [Seg::Name(c), Seg::Key(k), Seg::Name(_)] if c == "constraints" => Some((Part::Constraint(n(k)), tail)),
            [Seg::Name(p), Seg::Name(b), Seg::Key(bone), Seg::Name(c), Seg::Key(k), Seg::Name(_)] if p == "pose" && b == "bones" && c == "constraints" => Some((Part::BoneConstraint(n(bone), n(k)), tail)),
            _ => None,
        }
    }
    fn label(&self) -> String {
        match self {
            Part::Modifier(n) => format!("modifier \"{n}\""),
            Part::Constraint(n) => format!("constraint \"{n}\""),
            Part::BoneConstraint(b, n) => format!("constraint \"{n}\" of bone \"{b}\""),
        }
    }
}

/// Write animated values into a material or world: node sockets directly, the rest through JSON.
pub(crate) fn write_nodes<T: serde::Serialize + serde::de::DeserializeOwned>(t: &mut T, tree: fn(&mut T) -> &mut NodeTree, kind: Kind, sets: Vec<Set>) -> Vec<String> {
    let rest: Vec<Set> = sets.into_iter().filter(|s| !set_socket(tree(t), s)).collect();
    if rest.is_empty() { vec![] } else { props::apply(t, kind, &rest) }
}
/// `node_tree.nodes["Principled BSDF"].inputs["Roughness"].default_value`
fn set_socket(tree: &mut NodeTree, s: &Set) -> bool {
    let Ok(segs) = props::parse_path(s.path) else { return false };
    let [Seg::Name(_), Seg::Name(nodes), Seg::Key(node), Seg::Name(side), socket, rest @ ..] = &segs[..] else { return false };
    if nodes != "nodes" || !matches!(rest, [] | [Seg::Name(_)]) || rest.first().is_some_and(|r| *r != Seg::Name("default_value".into())) {
        return false;
    }
    let Some(node) = tree.nodes.get_mut(node) else { return false };
    let side = match &**side {
        "inputs" => &mut node.inputs,
        "outputs" => &mut node.outputs,
        _ => return false,
    };
    let slot = match socket {
        Seg::Key(k) => side.get_mut(k),
        Seg::Index(i) => side.get_index_mut(*i).map(|e| e.1),
        Seg::Name(_) => None,
    };
    let i = s.index as usize;
    match slot {
        Some(SocketValue::Float(f)) => *f = s.value,
        Some(SocketValue::Bool(b)) => *b = s.value >= 0.5,
        Some(SocketValue::Color(c)) if i < 4 => c[i] = s.value,
        Some(SocketValue::Vector(c)) if i < 3 => c[i] = s.value,
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(from: f32, to: f32) -> Action {
        let mut a = Action::default();
        a.key("location", 1.0, &[from, 0.0, 0.0], Interpolation::Linear);
        a.key("location", 11.0, &[to, 0.0, 0.0], Interpolation::Linear);
        a
    }
    fn x_at(d: &Doc, a: &AnimData, f: f32) -> Option<f32> {
        sample(d, a, f, &|_| Some(vec![5.0, 0.0, 0.0])).iter().find(|s| s.index == 0).map(|s| s.value)
    }
    fn strip(s: NlaStrip) -> AnimData {
        AnimData { nla_tracks: vec![NlaTrack { strips: vec![NlaStrip { action: "A".into(), frame_start: 10.0, frame_end: 20.0, action_frame_end: 11.0, ..s }], ..Default::default() }], ..Default::default() }
    }
    #[test]
    fn strips_repeat_reverse_scale_and_hold() {
        let mut d = Doc::empty();
        d.add_action("A", clip(0.0, 10.0));
        let base = NlaStrip::default;
        for (s, frames) in [
            (NlaStrip { repeat: 2.5, frame_end: 35.0, ..base() }, vec![(11.0, 1.0), (18.0, 8.0), (20.0, 0.0), (25.0, 5.0), (35.0, 5.0), (40.0, 5.0)]),
            (NlaStrip { scale: 0.5, repeat: 2.0, ..base() }, vec![(12.0, 4.0), (14.5, 9.0), (15.0, 0.0), (20.0, 10.0), (99.0, 10.0)]),
            (NlaStrip { use_reverse: true, ..base() }, vec![(10.0, 10.0), (13.0, 7.0), (20.0, 0.0), (30.0, 0.0)]),
            (NlaStrip { blend_in: 4.0, blend_type: NlaBlend::Add, ..base() }, vec![(11.0, 5.25), (12.0, 6.0), (15.0, 10.0)]),
        ] {
            let end = s.frame_end;
            let mut a = strip(s);
            if end != 2.0 {
                a.nla_tracks[0].strips[0].frame_end = end;
            }
            for (f, want) in frames {
                let got = x_at(&d, &a, f).unwrap();
                assert!((got - want).abs() < 1e-4, "{f}: {got} wanted {want} {a:?}");
            }
            assert_eq!(x_at(&d, &a, 5.0), None, "nothing plays before the strip");
        }
        let a = strip(NlaStrip { hold: false, ..base() });
        assert_eq!(x_at(&d, &a, 21.0), None);
    }
    #[test]
    fn strips_can_be_limited_to_bones() {
        let mut d = Doc::empty();
        let mut act = Action::default();
        for b in ["Arm", "Leg"] {
            act.key(&format!("pose.bones[\"{b}\"].location"), 1.0, &[1.0, 2.0, 3.0], Interpolation::Linear);
        }
        d.add_action("A", act);
        let a = strip(NlaStrip { bones: vec!["Arm".into()], ..Default::default() });
        let s = sample(&d, &a, 12.0, &|_| None);
        assert_eq!(s.len(), 3);
        assert!(s.iter().all(|s| s.path.contains("Arm")));
    }
    #[test]
    fn on_twos() {
        assert_eq!([1.0, 2.0, 2.9, 3.0, 4.5, 0.0].map(|f| held_frame(2, 1, f)), [1.0, 1.0, 1.0, 3.0, 3.0, -1.0]);
        assert_eq!(held_frame(1, 1, 2.5), 2.5);
    }
    #[test]
    fn settings_of_modifiers_constraints_and_sockets() {
        let mut o = Object { modifiers: vec![Modifier::new(ModifierKind::from_type("BEVEL").unwrap())], constraints: vec![Constraint::new(ConstraintKind::from_type("TRACK_TO").unwrap())], ..Default::default() };
        let set = |path, value| Set { path, index: 0, value };
        let bad = write_object(&mut o, vec![set("modifiers[\"Bevel\"].width", 0.4), set("constraints[\"Track To\"].influence", 0.25), set("modifiers[\"Gone\"].width", 1.0), set("location", 2.0)]);
        assert_eq!(bad.len(), 1, "{bad:?}");
        assert!(matches!(o.modifiers[0].kind, ModifierKind::Bevel { width, .. } if width == 0.4));
        assert_eq!((o.constraints[0].influence, o.location.x), (0.25, 2.0));
        let mut m = Material::default();
        let bad = write_nodes(&mut m, |m| &mut m.node_tree, Kind::Material, vec![set("node_tree.nodes[\"Principled BSDF\"].inputs[\"Roughness\"].default_value", 0.9), Set { path: "node_tree.nodes[\"Principled BSDF\"].inputs[\"Base Color\"].default_value", index: 1, value: 0.7 }]);
        assert!(bad.is_empty());
        let i = &m.node_tree.nodes["Principled BSDF"].inputs;
        assert_eq!((i["Roughness"].as_f32(), i["Base Color"].as_rgba()[1]), (0.9, 0.7));
    }
}
