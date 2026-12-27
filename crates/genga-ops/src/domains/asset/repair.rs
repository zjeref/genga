//! `asset.repair`: do what `asset.check` proposes, one call after another, and keep only what makes it better.

use super::check::{Check, Finding, measure};
use super::*;

/// Repair what asset.check found. Each `fix` is done and the asset is measured again: it stays only when one of the
/// faults is gone and nothing else got worse, otherwise it is taken back completely. So an answer with an empty
/// `repaired` means that nothing was changed.
///
/// `stays` lists what is still wrong and why; `check` is the last answer of asset.check.
#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Repair {
    /// the model (its mesh, not its skeleton); default: the active object
    pub object: Option<String>,
    /// only these, as asset.check calls them: ["holes", "loop"]; default: everything that has a `fix`
    pub checks: Option<Vec<String>>,
    /// what asset.check takes as well: the kind of the asset
    pub kind: Option<Kind>,
    /// triangles at most
    pub faces: Option<usize>,
    /// pixels per side of the textures at most
    pub texture: Option<u32>,
    /// metres from the ground to the top
    pub height: Option<f32>,
    /// the program that gets it
    pub engine: Option<Engine>,
}
/// The order of the calls: the shape first, then what hangs on it.
const ORDER: [&str; 13] = [
    "object.apply", "object.transform", "mesh.normals", "mesh.repair", "mesh.retopo", "mesh.uv_unwrap", "mesh.bake", "object.origin", "place.drop", "mesh.group", "asset.rig", "asset.move", "mesh.lod",
];
/// Calls at most; every one is measured again.
const MOST: usize = 16;

pub fn repair(s: &mut Session, p: Repair) -> Result<Value> {
    let ask = Check { object: p.object.clone(), kind: p.kind, faces: p.faces, texture: p.texture, height: p.height, engine: p.engine };
    let (mut told, mut wrong) = within(s, 0.0, 0.1, |s| measure(s, ask.clone()))?;
    if let Some(l) = &p.checks {
        let all: Vec<&str> = wrong.iter().map(|w| w.check).collect();
        if let Some(x) = l.iter().find(|x| !all.contains(&&***x)) {
            return Err(Error::invalid(if all.is_empty() { format!("asset.check finds nothing wrong, so there is no \"{x}\" to repair") } else { format!("asset.check finds no \"{x}\" here; it finds {}", all.iter().copied().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(", ")) }));
        }
    }
    let ask = Check { object: told["object"].as_str().map(String::from), ..ask };
    let wanted = |w: &Finding| w.fix.is_object() && p.checks.as_ref().is_none_or(|l| l.iter().any(|c| c == w.check));
    let (mut tried, mut repaired): (Vec<Value>, Vec<Value>) = (vec![], vec![]);
    let mut why: Vec<(&str, String, String)> = vec![];
    for k in 0..MOST {
        let Some((fix, of)) = next(&wrong, &wanted, &tried) else { break };
        tried.push(fix.clone());
        let op = fix["op"].as_str().unwrap_or_default().to_string();
        let left = wrong.iter().filter(|w| wanted(w)).count().max(1) as f32;
        let from = 0.1 + 0.9 * k as f32 / (k as f32 + left);
        let to = from + (1.0 - from) / left;
        let before = s.doc.clone();
        let done = within(s, from, to, |s| {
            s.sub(&op, fix["params"].clone())?;
            let mut r = measure(s, ask.clone())?;
            // a repair may need a second one: what gets another size is scaled, and that has to be applied
            for _ in 0..2 {
                let Some(more) = r.1.iter().find(|n| n.fix.is_object() && !wrong.iter().any(|w| same(w, n))).map(|n| n.fix.clone()) else { break };
                s.sub(more["op"].as_str().unwrap_or_default(), more["params"].clone())?;
                r = measure(s, ask.clone())?;
            }
            Ok(r)
        });
        // to be stopped is no result
        if let Err(e) = &done {
            if e.to_string() == "cancelled" {
                return done.map(|r| r.0);
            }
        }
        let bad = match done {
            Ok((t, now)) => match worse(&wrong, &now, &of) {
                None => {
                    repaired.extend(of.iter().filter(|i| !now.iter().any(|n| same(n, &wrong[**i]))).map(|i| json!({ "check": wrong[*i].check, "text": wrong[*i].text, "by": fix })));
                    (told, wrong) = (t, now);
                    continue;
                }
                Some(x) => x,
            },
            Err(e) => format!("{op} did not work: {e}"),
        };
        s.doc = before;
        why.extend(of.iter().map(|i| (wrong[*i].check, wrong[*i].of.clone(), bad.clone())));
    }
    let stays: Vec<Value> = wrong
        .iter()
        .map(|w| {
            let known = why.iter().rev().find(|y| (y.0, &y.1) == (w.check, &w.of)).map(|y| y.2.clone());
            let why = known.unwrap_or_else(|| if w.fix.is_null() { "no call repairs it; it needs the editor".into() } else { "it was not asked for".into() });
            json!({ "check": w.check, "text": w.text, "why": why })
        })
        .collect();
    Ok(json!({ "object": told["object"], "repaired": repaired, "stays": stays, "check": told }))
}
/// The next call, and the findings it is for. Moves of one figure are made in one call.
fn next(wrong: &[Finding], wanted: &dyn Fn(&Finding) -> bool, tried: &[Value]) -> Option<(Value, Vec<usize>)> {
    let moves = |f: &Value| f["op"] == "asset.move" && f["params"]["moves"].is_array();
    let mut calls: Vec<(Value, Vec<usize>)> = vec![];
    for (i, w) in wrong.iter().enumerate().filter(|(_, w)| wanted(w)) {
        match calls.iter_mut().find(|(c, _)| *c == w.fix || moves(c) && moves(&w.fix) && c["params"]["object"] == w.fix["params"]["object"]) {
            Some((c, of)) => {
                if *c != w.fix {
                    let list = c["params"]["moves"].as_array_mut().expect("asked above");
                    for m in w.fix["params"]["moves"].as_array().into_iter().flatten() {
                        if !list.contains(m) {
                            list.push(m.clone());
                        }
                    }
                }
                of.push(i);
            }
            None => calls.push((w.fix.clone(), vec![i])),
        }
    }
    calls.retain(|c| !tried.contains(&c.0));
    let place = |f: &Value| ORDER.iter().position(|o| f["op"] == *o).unwrap_or(ORDER.len());
    calls.into_iter().min_by_key(|c| place(&c.0))
}
fn same(a: &Finding, b: &Finding) -> bool {
    (a.check, &a.of) == (b.check, &b.of)
}
/// Why a repair does not count: something else is new or worse, or what it was for is still there.
fn worse(was: &[Finding], now: &[Finding], of: &[usize]) -> Option<String> {
    // with its first skeleton one can measure what follows it; those findings are not new
    let first_bones = was.iter().any(|w| w.check == "skeleton") && !now.iter().any(|w| w.check == "skeleton");
    for n in now {
        match was.iter().find(|w| same(w, n)) {
            None if first_bones && matches!(n.check, "weights" | "stiff" | "held" | "moves" | "loop" | "feet" | "through") => {}
            None => return Some(format!("the repair was taken back, because it left something new: {}", n.text)),
            // where it stands changes with its size, and has a repair of its own that comes later
            Some(_) if matches!(n.check, "ground" | "pivot") => {}
            Some(w) if n.much > w.much * 1.05 + 1e-6 => return Some(format!("the repair was taken back, because this got worse: {}", n.text)),
            Some(_) => {}
        }
    }
    of.iter().all(|i| now.iter().any(|n| same(n, &was[*i]))).then(|| "the repair was taken back, because it is still wrong afterwards".to_string())
}

#[cfg(test)]
mod tests {
    use super::super::{check, shelf, tests::{found, judge, walker}};
    use super::*;

    /// Nothing at all is different: not even a copy was made.
    fn untouched(a: &Doc, b: &Doc) -> bool {
        a.objects.len() == b.objects.len()
            && a.objects.iter().all(|(n, o)| b.objects.get(n).is_some_and(|x| Arc::ptr_eq(o, x)))
            && a.meshes.iter().all(|(n, o)| b.meshes.get(n).is_some_and(|x| Arc::ptr_eq(o, x)))
            && a.actions.iter().all(|(n, o)| b.actions.get(n).is_some_and(|x| Arc::ptr_eq(o, x)))
    }
    fn finding(check: &'static str, of: &str, much: f32) -> Finding {
        Finding { check, of: of.into(), much, text: format!("{check} {of}"), fix: Value::Null }
    }
    /// A repair counts when its fault is gone and nothing else is new or worse.
    #[test]
    fn what_counts_as_better() {
        let was = [finding("hidden", "Goblin", 0.03), finding("loop", "turned", 4.0)];
        let ok = |now: &[Finding]| worse(&was, now, &[0]).is_none();
        assert!(ok(&[finding("loop", "turned", 4.1)]));
        assert!(!ok(&[finding("loop", "turned", 9.0)]), "the loop got worse");
        assert!(!ok(&[finding("loop", "turned", 4.0), finding("holes", "Goblin", 0.01)]), "it opened a hole");
        assert!(!ok(&[finding("hidden", "Goblin", 0.02), finding("loop", "turned", 4.0)]), "it is still there");
        // the first skeleton makes its weights and moves something one can measure
        let was = [finding("skeleton", "", 1.0)];
        assert!(worse(&was, &[finding("weights", "none", 3.0)], &[0]).is_none() && worse(&was, &[finding("holes", "", 1.0)], &[0]).is_some());
    }
    #[test]
    fn everything_that_can_be_repaired_is() {
        let mut s = Session::with(Doc::empty());
        s.call("object.add", json!({ "type": "rounded_box", "name": "Crate", "size": [0.6, 0.5, 0.4], "location": [0, 0, 3], "color": "#a06030" })).unwrap();
        s.doc.object_mut("Crate").unwrap().scale = Vec3::splat(2.0);
        let p = json!({ "object": "Crate", "height": 0.4, "texture": 256 });
        let first = found(&judge(&mut s, p.clone()));
        let depth = s.undo_depth();
        let r = s.call("asset.repair", p.clone()).unwrap().result;
        assert_eq!((&r["stays"], &r["check"]["finished"]), (&json!([]), &json!(true)), "{r}");
        assert!(first.len() >= 3 && r["repaired"].as_array().unwrap().len() >= 3, "{first:?} {r}");
        assert_eq!((judge(&mut s, p.clone())["finished"].as_bool(), s.undo_depth()), (Some(true), depth + 1), "one step to undo");
        // nothing is left to do, and only one subject can be asked for
        let e = s.call("asset.repair", json!({ "object": "Crate", "height": 0.4, "texture": 256, "checks": ["holes"] })).unwrap_err().to_string();
        assert!(e.contains("nothing wrong"), "{e}");
        s.doc.object_mut("Crate").unwrap().location.z += 1.0;
        s.doc.object_mut("Crate").unwrap().scale = Vec3::splat(2.0);
        let r = s.call("asset.repair", json!({ "object": "Crate", "texture": 256, "checks": ["ground"] })).unwrap().result;
        assert!(r["repaired"][0]["check"] == "ground" && r["stays"].to_string().contains("not asked for"), "{r}");
    }
    /// A move of asset.move comes out the same, so no call is offered; one that came from elsewhere cannot be made
    /// for this skeleton, and then nothing has changed.
    #[test]
    fn what_does_not_help_changes_nothing() {
        for made in [true, false] {
            let mut s = walker(&[(1.0, -20.0), (7.0, 20.0), (13.0, 0.0)], false);
            if made {
                let o = s.doc.object_mut("Rig").unwrap();
                let list = o.props["moves"][0].clone();
                o.props.insert("moves".into(), json!({ "walk": list }));
            }
            let r = judge(&mut s, json!({}));
            let w = r["wrong"].as_array().unwrap().iter().find(|w| w["check"] == "loop").unwrap_or_else(|| panic!("{r}")).clone();
            assert_eq!(w["fix"].is_null(), made, "{w}");
            let before = s.doc.clone();
            let r = s.call("asset.repair", json!({ "checks": ["loop"] })).unwrap().result;
            assert!(untouched(&before, &s.doc), "{r}");
            assert_eq!(r["repaired"], json!([]), "{r}");
            let why = r["stays"].as_array().unwrap().iter().find(|w| w["check"] == "loop").unwrap()["why"].as_str().unwrap().to_string();
            assert!(why.contains(if made { "editor" } else { "asset.move did not work" }) || !made && why.contains("taken back"), "{why}");
        }
    }
    /// Three splinters inside are no fault, a whole wall is; and taking pieces away opens no hole.
    #[test]
    fn hidden_pieces() {
        let ball = genga_core::Primitive::from_name("ico_sphere").unwrap().build();
        let with = |size: f32, copies: usize| {
            let mut s = Session::with(Doc::empty());
            s.call("object.add", json!({ "type": "uv_sphere", "name": "Pot", "size": 1.0, "location": [0, 0, 0.5], "color": "#a06030" })).unwrap();
            let m = s.doc.mesh_of("Pot").unwrap().clone();
            let (mut pos, mut faces): (Vec<Vec3>, Vec<Vec<u32>>) = (m.positions.to_vec(), m.faces().map(|f| f.to_vec()).collect());
            for k in 0..copies {
                let n = pos.len() as u32;
                pos.extend(ball.positions.iter().map(|p| *p * size + vec3(0.12 * k as f32 - 0.1, 0.0, 0.0)));
                faces.extend(ball.faces().map(|f| f.iter().map(|v| v + n).collect::<Vec<_>>()));
            }
            // one triangle inside
            if copies == 0 {
                let n = pos.len() as u32;
                pos.extend([vec3(0.0, 0.0, 0.0), vec3(0.05, 0.0, 0.0), vec3(0.0, 0.05, 0.0)]);
                faces.push(vec![n, n + 1, n + 2]);
            }
            *s.doc.mesh_of_mut("Pot").unwrap() = Mesh::from_polygons(pos, &faces, &[]).unwrap();
            s
        };
        let mut s = with(0.05, 0);
        let r = judge(&mut s, json!({ "object": "Pot" }));
        assert!(!found(&r).contains(&"hidden".to_string()) && r["model"]["hidden_pieces"] == json!(1), "{r}");
        let mut s = with(0.05, 3);
        let r = judge(&mut s, json!({ "object": "Pot" }));
        assert!(found(&r).contains(&"hidden".to_string()), "{r}");
        let r = s.call("asset.repair", json!({ "object": "Pot", "checks": ["hidden"] })).unwrap().result;
        assert_eq!((&r["repaired"][0]["check"], &r["check"]["model"]["hidden_pieces"]), (&json!("hidden"), &json!(0)), "{r}");
        assert!(check::inside_shows(s.doc.mesh_of("Pot").unwrap()) < 0.002);
    }

    /// 18 pictures at 30 a second are 0.6 s, in whatever scene they come.
    #[test]
    fn moves_keep_their_seconds() {
        let asset = || {
            let mut s = walker(&[(1.0, -20.0), (10.0, 20.0), (19.0, -20.0)], false);
            s.doc.scene_mut().fps = 30.0;
            let act = s.doc.objects["Rig"].props["moves"][0]["action"].as_str().unwrap().to_string();
            s.doc.action_mut(&act).unwrap().fcurves.iter_mut().for_each(|c| c.modifiers.push(FModifier::Cycles { mode_before: CycleMode::Repeat, mode_after: CycleMode::Repeat, cycles_before: 0, cycles_after: 0 }));
            let o = s.doc.object_mut("Rig").unwrap();
            o.props.insert("moves".into(), json!({ "walk": { "name": "walk", "action": act, "frames": [1, 19], "loop": true, "seconds": 0.6 } }));
            let strip = NlaStrip { name: "walk".into(), action: act, frame_start: 1.0, frame_end: 19.0, action_frame_start: 1.0, action_frame_end: 19.0, ..Default::default() };
            o.animation.nla_tracks = vec![NlaTrack { name: "walk".into(), mute: true, strips: vec![strip], ..Default::default() }];
            s.doc
        };
        // how the thigh stands at a moment
        let pose = |d: &Doc, object: &str, seconds: f32| {
            let (new, [from, _]) = crate::domains::asset_playing(d, object, "walk").unwrap();
            let owner = check::skeleton_of(d, object).unwrap();
            let r = genga_eval::Evaluator::new().range(&new, &[&owner], &[from + seconds * d.scene.fps]).unwrap();
            r[0][0].bones[1].transform_point3(vec3(0.0, 1.0, 0.0))
        };
        let own = asset();
        for (busy, fps) in [(false, 30.0), (true, 24.0)] {
            let mut s = Session::with(Doc::empty());
            s.doc.scene_mut().fps = 24.0;
            if busy {
                s.call("object.add", json!({ "type": "cube", "name": "Ball" })).unwrap();
                s.call("anim.keys", json!({ "object": "Ball", "path": "location.z", "keys": [[1, 0], [13, 2]] })).unwrap();
            }
            let n = shelf::bring(&mut s, asset(), "Walker", Vec3::ZERO, Path::new("/nowhere")).unwrap();
            assert_eq!(s.doc.scene.fps, fps);
            let m = &crate::domains::asset_moves(&s.doc, &n)[0];
            assert!(((m.frames[1] - m.frames[0]) / fps - 0.6).abs() < 1e-5, "{m:?}");
            for t in [0.0, 0.11, 0.3, 0.47, 0.6, 0.75] {
                let (a, b) = (pose(&own, "Walker", t), pose(&s.doc, &n, t));
                assert!(a.distance(b) < 1e-3, "after {t} s it stands at {b} and not at {a}");
            }
            let r = judge(&mut s, json!({ "object": n }));
            assert!(!found(&r).contains(&"loop".to_string()) && r["moves"][0]["loop_gap"].as_f64().unwrap() < 0.01, "{r}");
            // the file says the same
            let to = std::env::temp_dir().join(format!("genga-seconds-{fps}-{}", std::process::id()));
            let r = s.call("asset.export", json!({ "object": n, "path": to, "engine": "web", "preview": false })).unwrap().result;
            let glb = std::fs::read_dir(&to).unwrap().flatten().map(|f| f.path()).find(|p| p.extension().is_some_and(|e| e == "glb")).unwrap_or_else(|| panic!("{r}"));
            let back = genga_io::import_at(&glb, &Default::default(), 30.0).unwrap().doc;
            let long: Vec<f32> = back.objects.values().flat_map(|o| &o.animation.nla_tracks).flat_map(|t| &t.strips).map(|x| (x.frame_end - x.frame_start) / 30.0).collect();
            assert!(!long.is_empty() && long.iter().all(|l| (l - 0.6).abs() < 0.002), "{long:?} {r}");
            std::fs::remove_dir_all(to).unwrap();
        }
    }
}
