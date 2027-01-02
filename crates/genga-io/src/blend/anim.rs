//! Actions, NLA tracks and drivers. Genga keeps one action per datablock, so the curves of shape keys
//! join those of the object, and those of a node tree belong to the material.

use super::{file::*, *};

/// Where curves come from; paths are written relative to it.
#[derive(Clone, Copy)]
enum From<'a> {
    Object,
    ShapeKeys,
    /// nodes of a material or world
    Nodes(At<'a>),
    Plain,
}

/// Values that a curve's modifiers change: `y = a + b * x`
fn line(c: &At) -> Option<[f32; 2]> {
    let m = c.list("modifiers").into_iter().find(|m| m.int("type") == 1 && m.int("flag") & 2 == 0)?.to("data")?;
    let b = m.bytes_at("coefficients")?;
    let v: Vec<f32> = b.chunks_exact(4).take(m.int("arraysize").max(0) as usize).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
    (m.int("mode") == 0 && v.len() == 2 && v.iter().all(|v| v.is_finite())).then(|| [v[0], v[1]])
}

fn keyframes(c: &At) -> Vec<Keyframe> {
    let n = c.int("totvert").max(0) as usize;
    let mut out: Vec<Keyframe> = vec![];
    if let Some(r) = c.rows("bezt", "BezTriple") {
        let v = r.floats::<9>("vec");
        let int = |f: &str| r.ints(f);
        let (ipo, h1, h2, easing) = (int("ipo"), int("h1"), int("h2"), int("easing"));
        let handle = |h: i32| match h {
            0 => HandleType::Free,
            1 => HandleType::Auto,
            2 => HandleType::Vector,
            3 => HandleType::Aligned,
            _ => HandleType::AutoClamped,
        };
        use Interpolation::*;
        for i in 0..v.len().min(n) {
            let p = v[i];
            if p.iter().any(|x| !x.is_finite()) {
                continue;
            }
            out.push(Keyframe {
                frame: p[3],
                value: p[4],
                interpolation: [Constant, Linear, Bezier, Back, Bounce, Circ, Cubic, Elastic, Expo, Quad, Quart, Quint, Sine].get(ipo[i] as usize).copied().unwrap_or(Bezier),
                easing: [Easing::Auto, Easing::EaseIn, Easing::EaseOut, Easing::EaseInOut].get(*easing.get(i).unwrap_or(&0) as usize).copied().unwrap_or(Easing::Auto),
                handle_left: [p[0], p[1]],
                handle_right: [p[6], p[7]],
                handle_left_type: handle(h1[i]),
                handle_right_type: handle(h2[i]),
            });
        }
    } else if let Some(r) = c.rows("fpt", "FPoint") {
        // baked: a value per frame
        out = r.floats::<2>("vec").into_iter().take(n).filter(|p| p[0].is_finite() && p[1].is_finite()).map(|p| Keyframe { interpolation: Interpolation::Linear, ..Keyframe::new(p[0], p[1]) }).collect();
    }
    if !out.is_sorted_by(|a, b| a.frame <= b.frame) {
        out.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    }
    out
}

/// `text` between the quotes that start at `at`, and what follows the closing bracket.
fn quoted(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix("[\"")?;
    let mut skip = false;
    for (i, c) in rest.char_indices() {
        match c {
            _ if skip => skip = false,
            '\\' => skip = true,
            '"' => return Some((&rest[..i], rest[i + 1..].strip_prefix(']')?)),
            _ => {}
        }
    }
    None
}

impl<'a> Import<'a> {
    /// The path in Genga, or `None` when Genga has no such property.
    fn path(&self, path: &str, from: From<'a>) -> Option<String> {
        match from {
            From::ShapeKeys => {
                let (name, rest) = quoted(path.strip_prefix("key_blocks")?)?;
                (rest == ".value").then(|| format!("shape_keys[\"{name}\"]"))
            }
            From::Nodes(tree) => {
                let (name, rest) = quoted(path.strip_prefix("nodes")?)?;
                let plain = name.replace("\\\"", "\"").replace("\\\\", "\\");
                let n = tree.list("nodes").into_iter().find(|n| n.text("name") == plain)?;
                let head = format!("node_tree.nodes[\"{name}\"]");
                let output = rest.starts_with(".outputs[");
                let Some((i, rest)) = rest.strip_prefix(".inputs[").or(rest.strip_prefix(".outputs[")).and_then(|r| r.split_once(']')) else {
                    // a setting of the node itself
                    return Some(format!("{head}.props{rest}"));
                };
                let all = n.list(if output { "outputs" } else { "inputs" });
                let s = match i.parse::<usize>() {
                    Ok(i) => *all.get(i)?,
                    Err(_) => all.iter().find(|s| s.text("name") == i.trim_matches('"')).copied()?,
                };
                let name = self.socket_of(&n, &s, output)?;
                Some(format!("{head}.{}[\"{name}\"]{rest}", if output { "outputs" } else { "inputs" }))
            }
            From::Object => {
                // custom properties of bones live on the object
                if let Some((bone, rest)) = path.strip_prefix("pose.bones").and_then(quoted) {
                    if let Some((prop, "")) = quoted(rest) {
                        return Some(format!("[\"{bone}.{prop}\"]"));
                    }
                }
                Some(path.into())
            }
            From::Plain => Some(path.into()),
        }
    }

    fn curve_of(&self, c: &At<'a>, from: From<'a>) -> Option<FCurve> {
        let data_path = self.path(&c.text_at("rna_path"), from)?;
        let mut keyframes = keyframes(c);
        let mut extrapolation = if c.int("extend") == 1 { Extrapolation::Linear } else { Extrapolation::Constant };
        if let Some([a, b]) = line(c) {
            if keyframes.is_empty() {
                // a line and nothing else: "animate path"
                keyframes = [0.0, 100.0].map(|f| Keyframe { interpolation: Interpolation::Linear, ..Keyframe::new(f, a + b * f) }).to_vec();
                extrapolation = Extrapolation::Linear;
            } else {
                let y = |v: &mut f32| *v = a + b * *v;
                keyframes.iter_mut().for_each(|k| [&mut k.value, &mut k.handle_left[1], &mut k.handle_right[1]].into_iter().for_each(y));
            }
        }
        if keyframes.is_empty() {
            return None;
        }
        let mut modifiers = vec![];
        for m in c.list("modifiers").iter().filter(|m| m.int("flag") & 2 == 0) {
            let Some(d) = m.to("data") else { continue };
            match m.int("type") {
                4 => {
                    let mode = |n: i64| match n {
                        0 => CycleMode::None,
                        2 => CycleMode::RepeatOffset,
                        3 => CycleMode::Mirror,
                        _ => CycleMode::Repeat,
                    };
                    modifiers.push(FModifier::Cycles { mode_before: mode(d.int("before_mode")), mode_after: mode(d.int("after_mode")), cycles_before: d.int("before_cycles").max(0) as u32, cycles_after: d.int("after_cycles").max(0) as u32 });
                }
                5 => modifiers.push(FModifier::Noise { strength: d.f("strength"), scale: d.f("size"), phase: d.f("phase"), offset: d.f("offset") }),
                9 => modifiers.push(FModifier::Stepped { frame_step: d.f("step_size"), frame_offset: d.f("offset") }),
                _ => {}
            }
        }
        Some(FCurve { data_path, array_index: c.int("array_index").max(0) as u32, keyframes, extrapolation, modifiers, mute: c.on("flag", 16) })
    }

    /// The curves of an action, for one slot of it.
    fn curves(action: &At<'a>, slot: i64) -> Vec<At<'a>> {
        if action.int("layer_array_num") > 0 {
            let data = action.array("strip_keyframe_data_array");
            let mut out = vec![];
            for layer in action.array("layer_array").into_iter().flatten() {
                for strip in layer.array("strip_array").into_iter().flatten() {
                    let Some(Some(d)) = usize::try_from(strip.int("data_index")).ok().and_then(|i| data.get(i)) else { continue };
                    for bag in d.array("channelbag_array").into_iter().flatten().filter(|b| b.int("slot_handle") == slot) {
                        out.extend(bag.array("fcurve_array").into_iter().flatten());
                    }
                }
            }
            return out;
        }
        action.list("curves")
    }

    fn action_curves(&mut self, address: u64, slot: i64, from: From<'a>, who: &str) -> Vec<FCurve> {
        let Some((_, a)) = self.f.datablock(address).filter(|(c, _)| c == b"AC") else { return vec![] };
        let all = Self::curves(&a, slot);
        let keys: usize = all.iter().map(|c| c.int("totvert").max(0) as usize).fold(0, usize::saturating_add);
        if keys > self.f.size() || !self.spend(keys * size_of::<Keyframe>()) {
            return vec![];
        }
        let mut out = Vec::with_capacity(all.len());
        for c in &all {
            match self.curve_of(c, from) {
                Some(c) => out.push(c),
                None if c.int("totvert") > 0 => self.lacks(format!("an animated \"{}\", which Genga cannot animate", c.text_at("rna_path")), who),
                None => {}
            }
        }
        out
    }

    /// The name of an action in the document; the same action of the file becomes one action.
    fn action(&mut self, address: u64, slot: i64, from: From<'a>, who: &str) -> Option<String> {
        if let Some(n) = self.actions.get(&(address, slot)) {
            return Some(n.clone());
        }
        let fcurves = self.action_curves(address, slot, from, who);
        if fcurves.is_empty() {
            return None;
        }
        let (_, a) = self.f.datablock(address)?;
        let n = self.doc.add_action(&id_name(&a), Action { fcurves });
        self.actions.insert((address, slot), n.clone());
        Some(n)
    }

    fn animation(&mut self, x: &At<'a>, from: From<'a>, who: &str) -> AnimData {
        let mut out = AnimData::default();
        let Some(a) = x.to("adt") else { return out };
        out.action = self.action(a.address("action"), a.int("slot_handle"), from, who);
        for t in a.list("nla_tracks") {
            let mut strips = vec![];
            for s in t.list("strips") {
                let Some(action) = self.action(s.address("act"), s.int("action_slot_handle"), from, who) else {
                    if !s.list("strips").is_empty() {
                        self.lacks("a meta strip in the NLA, which was left out", who);
                    }
                    continue;
                };
                let strip = NlaStrip {
                    name: s.text("name"),
                    action,
                    frame_start: s.f("start"),
                    frame_end: s.f("end"),
                    action_frame_start: s.f("actstart"),
                    action_frame_end: s.f("actend"),
                    scale: s.f_or("scale", 1.0),
                    repeat: s.f_or("repeat", 1.0),
                    use_reverse: s.on("flag", 2048),
                    blend_type: match s.int("blendmode") {
                        1 => NlaBlend::Add,
                        2 => NlaBlend::Subtract,
                        3 => NlaBlend::Multiply,
                        4 => NlaBlend::Combine,
                        _ => NlaBlend::Replace,
                    },
                    influence: if s.on("flag", 32) { 1.0 } else { s.f_or("influence", 1.0) },
                    blend_in: s.f("blendin"),
                    blend_out: s.f("blendout"),
                    hold: s.int("extendmode") != 2,
                    mute: s.on("flag", 4096),
                    ..Default::default()
                };
                strips.push(strip);
            }
            if !strips.is_empty() {
                out.nla_tracks.push(NlaTrack { name: t.text("name"), mute: t.on("flag", 4), strips });
            }
        }
        for c in a.list("drivers") {
            if let Some(d) = self.driver(&c, from, who) {
                out.drivers.push(d);
            }
        }
        out
    }

    fn driver(&mut self, c: &At<'a>, from: From<'a>, who: &str) -> Option<Driver> {
        let d = c.to("driver")?;
        let path = c.text_at("rna_path");
        let Some(data_path) = self.path(&path, from) else {
            self.lacks(format!("a driver on \"{path}\", which Genga cannot drive"), who);
            return None;
        };
        let mut variables: Vec<DriverVar> = vec![];
        let written = d.int("type") == 1;
        for v in d.list("variables") {
            let t = v.subs("targets");
            let Some(first) = t.first() else { continue };
            // a sum or a mean does not mind what its parts are called, but Genga writes them out
            let name = if written { v.text("name") } else { format!("v{}", variables.len()) };
            let mut out = DriverVar { name, ..Default::default() };
            let bone = |t: &At| t.text("pchan_name");
            match v.int("type") {
                0 => {
                    let (kind, id, path) = self.target(first)?;
                    (out.kind, out.id_type, out.id, out.data_path) = (DriverVarKind::SingleProp, kind.into(), id, path);
                }
                n => {
                    out.kind = match n {
                        1 => DriverVarKind::RotationDiff,
                        2 => DriverVarKind::LocDiff,
                        _ => DriverVarKind::Transforms,
                    };
                    out.id_type = "objects".into();
                    out.id = self.name_at(first, "id").unwrap_or_default();
                    out.bone = bone(first);
                    if let Some(second) = t.get(1).filter(|_| n < 3) {
                        out.id2 = self.name_at(second, "id").unwrap_or_default();
                        out.bone2 = bone(second);
                    }
                    let channel = ["LOC_X", "LOC_Y", "LOC_Z", "ROT_X", "ROT_Y", "ROT_Z", "SCALE_X", "SCALE_Y", "SCALE_Z", "SCALE_AVG", "ROT_W"];
                    out.transform_type = channel.get(first.int("transChan") as usize).unwrap_or(&"LOC_X").to_string();
                    out.space = if first.int("flag") & 4 != 0 { Space::Local } else { Space::World };
                }
            }
            variables.push(out);
        }
        let names: Vec<String> = variables.iter().map(|v| v.name.clone()).collect();
        let mut expression = match d.int("type") {
            1 => d.text("expression"),
            _ if names.is_empty() => "0".into(),
            0 => format!("({}) / {}", names.join(" + "), names.len()),
            2 => names.join(" + "),
            3 => format!("min({})", names.join(", ")),
            _ => format!("max({})", names.join(", ")),
        };
        // the curve of a driver bends its result
        if let Some([a, b]) = line(c).filter(|l| *l != [0.0, 1.0]) {
            expression = format!("{a} + {b} * ({expression})");
        }
        let keys = keyframes(c);
        if keys.len() > 64 {
            self.lacks("a driver whose curve has more than 64 keys, which was left straight", who);
        } else if keys.len() >= 2 {
            let straight = keys.len() == 2 && c.int("extend") == 1 && keys.iter().all(|k| (k.frame - k.value).abs() < 1e-5);
            if !straight {
                let x = format!("({expression})");
                let part = |a: &Keyframe, b: &Keyframe| format!("({} + ({x} - {}) * {})", a.value, a.frame, (b.value - a.value) / (b.frame - a.frame).max(1e-6));
                let ends = c.int("extend") == 1;
                let mut all = if ends { part(&keys[keys.len() - 2], &keys[keys.len() - 1]) } else { keys[keys.len() - 1].value.to_string() };
                for w in keys.windows(2).rev() {
                    all = format!("({} if {x} < {} else {all})", part(&w[0], &w[1]), w[1].frame);
                }
                expression = if ends { all } else { format!("({} if {x} < {} else {all})", keys[0].value, keys[0].frame) };
            }
        }
        let names: Vec<&str> = names.iter().map(|n| &**n).collect();
        if let Err(e) = genga_eval::Expr::parse(&expression, &names) {
            self.lacks(format!("the driver expression `{}` ({e})", crate::shorten(&d.text("expression"))), who);
            return None;
        }
        Some(Driver { data_path, array_index: c.int("array_index").max(0) as u32, expression, variables, mute: c.on("flag", 16) })
    }

    /// What a driver variable reads: kind of datablock, its name, the path.
    fn target(&mut self, t: &At<'a>) -> Option<(&'static str, String, String)> {
        let address = t.address("id");
        let (code, x) = self.f.datablock(address)?;
        let path = t.text_at("rna_path");
        let mut name = self.names.get(&address).cloned();
        let (kind, path) = match &code {
            b"OB" => ("objects", self.path(&path, From::Object)?),
            b"KE" => {
                // the object that wears these shape keys
                let mesh = x.address("from");
                let mesh = self.names.get(&mesh)?;
                name = self.doc.objects.iter().find(|(_, o)| o.data.name() == Some(mesh)).map(|(n, _)| n.clone());
                ("objects", self.path(&path, From::ShapeKeys)?)
            }
            b"MA" => ("materials", path),
            b"LA" => ("lights", path),
            b"CA" => ("cameras", path),
            b"AR" => ("armatures", path),
            b"SC" => {
                name = Some(String::new());
                ("scene", path)
            }
            _ => return None,
        };
        Some((kind, name?, path))
    }

    pub fn object_animation(&mut self, ob: &At<'a>, name: &str) {
        let mut a = self.animation(ob, From::Object, name);
        let key = ob.to("data").and_then(|d| d.to("key"));
        if let Some((key, adt)) = key.and_then(|k| Some((k, k.to("adt")?))) {
            let mut more = self.action_curves(adt.address("action"), adt.int("slot_handle"), From::ShapeKeys, name);
            match a.action.clone().filter(|_| !more.is_empty()) {
                Some(own) => {
                    let mut both = self.doc.action(&own).map(|a| a.fcurves.clone()).unwrap_or_default();
                    both.append(&mut more);
                    let n = self.doc.add_action(&own, Action { fcurves: both });
                    self.actions.entry((adt.address("action"), adt.int("slot_handle"))).or_insert(n.clone());
                    self.merged.push((own, n.clone()));
                    a.action = Some(n);
                }
                None => a.action = self.action(adt.address("action"), adt.int("slot_handle"), From::ShapeKeys, name).or(a.action),
            }
            let rest = self.animation_without_action(&key, From::ShapeKeys, name);
            a.nla_tracks.extend(rest.nla_tracks);
            a.drivers.extend(rest.drivers);
        }
        self.follow_paths(ob, name, &mut a);
        // changes on top of the place ("delta transforms") were added to the object's own values
        let delta = [("location", ob.vec3("dloc"), false), ("rotation_euler", ob.vec3("drot"), false), ("scale", ob.vec3("dscale"), true)];
        for (path, d, factor) in delta {
            if d == Vec3::ZERO || factor && d == Vec3::ONE {
                continue;
            }
            if let Some(act) = a.action.as_ref().and_then(|n| self.doc.action_mut(n).ok()) {
                for c in act.fcurves.iter_mut().filter(|c| c.data_path == path && c.array_index < 3) {
                    let d = d[c.array_index as usize];
                    for k in &mut c.keyframes {
                        [&mut k.value, &mut k.handle_left[1], &mut k.handle_right[1]].into_iter().for_each(|v| if factor { *v *= d } else { *v += d });
                    }
                }
            }
        }
        if let Ok(o) = self.doc.object_mut(name) {
            o.animation = a;
        }

        // ---- its data
        let Some(d) = ob.to("data") else { return };
        let Some(own) = self.doc.object(name).ok().and_then(|o| o.data.name().map(String::from)) else { return };
        let kind = match &self.doc.objects[name].data {
            ObjectData::Light(_) => Kind::Light,
            ObjectData::Camera(_) => Kind::Camera,
            ObjectData::Curve(_) => Kind::Curve,
            ObjectData::Font(_) => Kind::Text,
            _ => return,
        };
        self.data_animation(&d, kind, &own);
    }
    fn animation_without_action(&mut self, x: &At<'a>, from: From<'a>, who: &str) -> AnimData {
        AnimData { action: None, ..self.animation(x, from, who) }
    }
    fn data_animation(&mut self, d: &At<'a>, kind: Kind, own: &str) {
        if d.address("adt") == 0 || self.doc.animation(kind, own).is_ok_and(|a| *a != AnimData::default()) {
            return;
        }
        let a = self.animation(d, From::Plain, own);
        if let Ok(x) = self.doc.animation_mut(kind, own) {
            *x = a;
        }
    }

    /// Riding along a path is animated on the path in Blender, on the rider in Genga.
    fn follow_paths(&mut self, ob: &At<'a>, name: &str, a: &mut AnimData) {
        let mut found = vec![];
        for c in ob.list("constraints").iter().filter(|c| c.int("type") == 4) {
            let Some(d) = c.to("data").filter(|d| !d.on("followflag", 2)) else { continue };
            let Some(path) = d.to("tar").and_then(|t| t.to("data")) else { continue };
            let Some(adt) = path.to("adt") else { continue };
            let Some((_, act)) = self.f.datablock(adt.address("action")).filter(|(c, _)| c == b"AC") else { continue };
            let length = path.f_or("pathlen", 100.0).max(1.0);
            let offset = d.f("offset");
            for curve in Self::curves(&act, adt.int("slot_handle")).iter().filter(|c| c.text_at("rna_path") == "eval_time") {
                if let Some(mut curve) = self.curve_of(curve, From::Plain) {
                    curve.data_path = format!("constraints[{}].offset_factor", genga_core::props::quote(&c.text("name")));
                    let to = |v: &mut f32| *v = (*v - offset) / length;
                    curve.keyframes.iter_mut().for_each(|k| [&mut k.value, &mut k.handle_left[1], &mut k.handle_right[1]].into_iter().for_each(to));
                    found.push(curve);
                }
            }
        }
        if found.is_empty() {
            return;
        }
        let mut all = a.action.as_ref().and_then(|n| self.doc.action(n).ok()).map(|a| a.fcurves.clone()).unwrap_or_default();
        all.append(&mut found);
        self.merged.extend(a.action.take().map(|n| (n.clone(), n)));
        a.action = Some(self.doc.add_action(&format!("{name} Path"), Action { fcurves: all }));
    }

    pub fn scene_animation(&mut self, s: &At<'a>) {
        let a = self.animation(s, From::Plain, "the scene");
        self.doc.scene_mut().animation = a;
        // materials and worlds that were read along the way
        let owners: Vec<(u64, String)> = self.names.iter().map(|(a, n)| (*a, n.clone())).collect();
        for (address, name) in owners {
            let Some((code, x)) = self.f.datablock(address) else { continue };
            let kind = match &code {
                b"MA" => Kind::Material,
                b"WO" => Kind::World,
                _ => continue,
            };
            let mut a = self.animation(&x, From::Plain, &name);
            if let Some(t) = x.to("nodetree").filter(|t| t.address("adt") != 0) {
                let nodes = self.animation(&t, From::Nodes(t), &name);
                a.action = nodes.action.or(a.action);
                a.nla_tracks.extend(nodes.nla_tracks);
                a.drivers.extend(nodes.drivers);
            }
            if let Ok(x) = self.doc.animation_mut(kind, &name) {
                *x = a;
            }
        }
    }

    /// Takes out curves and drivers of modifiers and constraints that did not come over.
    pub fn dead_ends(&mut self) {
        let leads = |p: &str| p.contains("modifiers[") || p.contains("constraints[");
        // an action may play on several objects: a curve goes when it fits none of them
        let mut fits: HashMap<String, HashMap<String, bool>> = HashMap::new();
        let mut lost = vec![];
        for (name, o) in &self.doc.objects {
            let a = &o.animation;
            let ok = |p: &str| props::object_numbers(o, p).is_ok();
            for n in a.action.iter().chain(a.nla_tracks.iter().flat_map(|t| t.strips.iter().map(|s| &s.action))) {
                let Some(act) = self.doc.actions.get(n) else { continue };
                for c in act.fcurves.iter().filter(|c| leads(&c.data_path)) {
                    let known = fits.entry(n.clone()).or_default();
                    if known.get(&c.data_path) != Some(&true) {
                        known.insert(c.data_path.clone(), ok(&c.data_path));
                    }
                }
            }
            if a.drivers.iter().any(|d| leads(&d.data_path) && !ok(&d.data_path)) {
                lost.push(name.clone());
            }
        }
        for (n, known) in fits.into_iter().filter(|(_, k)| k.values().any(|ok| !ok)) {
            std::sync::Arc::make_mut(&mut self.doc.actions[&n]).fcurves.retain(|c| known.get(&c.data_path) != Some(&false));
            self.lacks("animation of modifiers or constraints that Genga does not have", &n);
        }
        for n in lost {
            let Ok(o) = self.doc.object_mut(&n) else { continue };
            let copy = o.clone();
            o.animation.drivers.retain(|d| !leads(&d.data_path) || props::object_numbers(&copy, &d.data_path).is_ok());
            self.lacks("drivers of modifiers or constraints that Genga does not have", &n);
        }
    }

    /// Actions that nothing plays at the moment: walks and gestures in store.
    pub fn loose_actions(&mut self) {
        let f = self.f;
        let played: HashSet<String> = self.doc.objects.values().flat_map(|o| o.animation.action.iter().chain(o.animation.nla_tracks.iter().flat_map(|t| t.strips.iter().map(|s| &s.action)))).cloned().collect();
        for (n, joined) in std::mem::take(&mut self.merged) {
            if !played.contains(&n) && self.doc.actions.shift_remove(&n).is_some() && joined != n {
                // the joined one is what the file calls by this name
                let _ = self.doc.rename(Kind::Action, &joined, &n);
                self.actions.values_mut().filter(|a| **a == joined).for_each(|a| *a = n.clone());
            }
        }
        let used: HashSet<u64> = self.actions.keys().map(|k| k.0).collect();
        for b in f.blocks.iter().filter(|b| &b.code == b"AC\0\0" && !used.contains(&b.address)) {
            let Some(a) = f.open(b) else { continue };
            let slots: Vec<i64> = if a.int("layer_array_num") > 0 { a.array("slot_array").into_iter().flatten().map(|s| s.int("handle")).collect() } else { vec![0] };
            for slot in slots {
                let Some(first) = Self::curves(&a, slot).first().map(|c| c.text_at("rna_path")) else { continue };
                if first.starts_with("nodes[") {
                    continue;
                }
                let from = if first.starts_with("key_blocks[") { From::ShapeKeys } else { From::Object };
                self.action(b.address, slot, from, "");
            }
        }
    }
}
