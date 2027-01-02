//! Actions, clips and drivers. Genga keeps one action per datablock; in Blender shape keys and nodes
//! are datablocks of their own, so an action is split by what its curves move.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Own,
    /// the shape keys of a mesh
    Keys,
    /// the nodes of a material or world
    Nodes,
}

/// `["Name"]rest` -> Name as it is written, rest
fn named(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix("[\"")?;
    let mut skip = false;
    let end = rest.char_indices().find(|(_, c)| {
        let end = *c == '"' && !skip;
        skip = *c == '\\' && !skip;
        end
    })?.0;
    Some((&rest[..end], rest[end + 1..].strip_prefix(']')?))
}
fn plain(name: &str) -> String {
    name.replace("\\\"", "\"").replace("\\\\", "\\")
}
/// Two letters that name a kind of datablock, as a number.
fn code(kind: Kind) -> i32 {
    let c = match kind {
        Kind::Object => b"OB",
        Kind::Mesh => b"ME",
        Kind::Material => b"MA",
        Kind::World => b"WO",
        Kind::Light => b"LA",
        Kind::Camera => b"CA",
        Kind::Armature => b"AR",
        Kind::Scene => b"SC",
        Kind::NodeGroup => b"NT",
        _ => b"CU",
    };
    i16::from_le_bytes(*c) as i32
}

impl Write {
    /// Blender's path for a property, and which of the datablocks it is in.
    fn path(&self, kind: Kind, name: &str, path: &str) -> Option<(Side, String)> {
        match kind {
            Kind::Object => {
                if let Some((key, rest)) = path.strip_prefix("data.").unwrap_or(path).strip_prefix("shape_keys").map(|p| p.strip_prefix(".key_blocks").unwrap_or(p)).and_then(named) {
                    return matches!(rest, "" | ".value").then(|| (Side::Keys, format!("key_blocks[\"{key}\"].value")));
                }
                if path.starts_with("expressions") {
                    return None;
                }
                // a modifier that became part of the shape has nothing to move any more
                if let Some((m, _)) = path.strip_prefix("modifiers").and_then(named) {
                    self.doc.objects.get(name)?.modifiers.iter().find(|x| x.name == plain(m))?;
                }
                Some((Side::Own, path.into()))
            }
            Kind::Material | Kind::World => {
                let Some(p) = path.strip_prefix("node_tree.nodes") else {
                    return Some((Side::Own, match path {
                        "mist_start" => "mist_settings.start".into(),
                        "mist_depth" => "mist_settings.depth".into(),
                        "mist_color" | "use_mist" => return None,
                        p => p.into(),
                    }));
                };
                let (node, rest) = named(p)?;
                let tree = if kind == Kind::World { &self.doc.worlds.get(name)?.node_tree } else { &self.doc.materials.get(name)?.node_tree };
                let n = tree.nodes.get(&plain(node))?;
                let head = format!("nodes[\"{node}\"]");
                if let Some(p) = rest.strip_prefix(".props.") {
                    return Some((Side::Nodes, format!("{head}.{p}")));
                }
                let output = rest.starts_with(".outputs");
                let (socket, _) = named(rest.strip_prefix(".outputs").or(rest.strip_prefix(".inputs"))?)?;
                Some((Side::Nodes, format!("{head}.{}.default_value", self.socket_path(n, None, output, &plain(socket))?)))
            }
            Kind::Scene => Some((Side::Own, match path {
                "view.exposure" => "view_settings.exposure".into(),
                "view.gamma" => "view_settings.gamma".into(),
                "gravity" => "gravity".into(),
                p if p.starts_with('[') => p.into(),
                _ => return None,
            })),
            _ => Some((Side::Own, path.into())),
        }
    }

    /// The animation of a datablock, or nothing when nothing moves.
    pub fn anim(&mut self, kind: Kind, name: &str, side: Side) -> To {
        let a = if self.animations { self.doc.animation(kind, name).cloned().unwrap_or_default() } else { AnimData::default() };
        let mut drivers = vec![];
        if side == Side::Nodes {
            drivers.extend(self.clocks(kind, name));
        }
        if a.is_empty() && drivers.is_empty() {
            return To(0);
        }
        let who = if name.is_empty() { "the scene" } else { name };
        let mut r = self.o.rec("AnimData");
        let mut used = !drivers.is_empty();
        if let Some(act) = &a.action {
            if let Some(to) = self.action(act, kind, name, side, a.step) {
                r.set("action", to);
                used = true;
            }
        }
        let mut tracks = vec![];
        for (i, t) in a.nla_tracks.iter().enumerate() {
            let mut strips = vec![];
            for s in &t.strips {
                let Some(act) = self.action(&s.action, kind, name, side, a.step) else { continue };
                let mut x = self.o.rec("NlaStrip");
                x.set("act", act).set("name", s.name.as_str()).set("start", s.frame_start).set("end", s.frame_end).set("actstart", s.action_frame_start).set("actend", s.action_frame_end);
                x.set("scale", s.scale).set("repeat", s.repeat).set("influence", s.influence).set("blendin", s.blend_in).set("blendout", s.blend_out).set("extendmode", if s.hold { 1 } else { 2 });
                x.set("blendmode", match s.blend_type { NlaBlend::Replace => 0, NlaBlend::Add => 1, NlaBlend::Subtract => 2, NlaBlend::Multiply => 3, NlaBlend::Combine => 4 });
                x.set("flag", (s.use_reverse as i32) << 11 | (s.mute as i32) << 12);
                strips.push(x);
                if !s.bones.is_empty() {
                    self.lacks("a clip for some of the bones only, which moves all of them in Blender", who);
                }
            }
            if !strips.is_empty() {
                let mut x = self.o.rec("NlaTrack");
                x.set("name", t.name.as_str()).set("flag", (t.mute as i32) << 2).set("index", i);
                self.o.list(&mut x, "strips", strips);
                tracks.push(x);
            }
        }
        used |= !tracks.is_empty();
        self.o.list(&mut r, "nla_tracks", tracks);
        for d in &a.drivers {
            match self.path(kind, name, &d.data_path) {
                Some((s, p)) if s == side => drivers.extend(self.driver(d, &p)),
                None if side == Side::Own => self.lacks(format!("a driver on \"{}\", which Blender does not have", d.data_path), who),
                _ => {}
            }
        }
        used |= !drivers.is_empty();
        self.o.list(&mut r, "drivers", drivers);
        if used { self.o.put(&r) } else { To(0) }
    }

    /// The part of an action that moves one datablock. It is written once for all that share it.
    fn action(&mut self, action: &str, kind: Kind, name: &str, side: Side, step: u32) -> Option<To> {
        // curves of nodes depend on the nodes, those of modifiers on the object, the rest is the same for all
        let owner = if side == Side::Nodes { name.to_string() } else { kind.plural().to_string() };
        let key = (action.to_string(), side, format!("{owner} {step}"));
        if let Some(a) = self.actions.get(&key) {
            return *a;
        }
        let a = self.doc.actions.get(action)?.clone();
        let mut curves = vec![];
        for c in &a.fcurves {
            match self.path(kind, name, &c.data_path) {
                Some((s, p)) if s == side => curves.push((c, p)),
                None if side == Side::Own => self.lacks(format!("the animation of \"{}\", which Blender does not have", c.data_path), action),
                _ => {}
            }
        }
        let to = (!curves.is_empty()).then(|| {
            // actions are datablocks: what is being made now waits until this one is written
            let waiting = self.o.park();
            let light = self.doc.lights.get(name).filter(|_| kind == Kind::Light).map_or(1.0, |l| data::strength(l.kind));
            let curves = curves.iter().map(|(c, p)| self.fcurve(c, p, if p == "energy" { light } else { 1.0 }, step)).collect();
            // the first part keeps the name of the action, the others get a word behind it
            let first = self.actions.iter().all(|(k, v)| k.0 != action || v.is_none());
            let (address, short) = self.ids[&(Kind::Action, action.to_string())].clone();
            let mut r = self.o.rec("bAction");
            if first {
                r.address = address;
            }
            let (more, of) = match side {
                Side::Own => ("", code(kind)),
                Side::Keys => (" Shapes", i16::from_le_bytes(*b"KE") as i32),
                Side::Nodes => (" Nodes", code(Kind::NodeGroup)),
            };
            let label = if first { short } else { unique_name(&format!("{}{more}", cut(&short, 50)), |n| self.labels.contains(n)) };
            self.labels.insert(label.clone());
            // kept even when nothing plays it
            r.set("id.name", &format!("AC{label}")).set("id.flag", 512).set("idroot", of);
            self.o.list(&mut r, "curves", curves);
            self.o.id(b"AC", &r);
            self.o.unpark(waiting);
            r.address
        });
        self.actions.insert(key, to);
        to
    }
    /// Actions that nothing plays yet, as motion of an object.
    pub fn unused_actions(&mut self) {
        if !self.animations {
            return;
        }
        for n in self.names(Kind::Action) {
            if !self.actions.iter().any(|(k, v)| k.0 == n && v.is_some()) {
                let a = self.doc.actions[&n].clone();
                let owner = a.fcurves.first().filter(|c| c.data_path.starts_with("node_tree")).and_then(|_| self.doc.materials.keys().next().cloned());
                let armature = self.doc.objects.iter().find(|o| matches!(o.1.data, ObjectData::Armature(_))).map(|o| o.0.clone());
                match owner {
                    Some(m) => _ = self.action(&n, Kind::Material, &m, Side::Nodes, 0),
                    None => _ = self.action(&n, Kind::Object, &armature.unwrap_or_default(), Side::Own, 0),
                }
            }
        }
    }

    fn fcurve(&mut self, c: &FCurve, path: &str, times: f32, step: u32) -> Rec {
        let mut r = self.o.rec("FCurve");
        let to = self.o.text(path);
        r.set("rna_path", to).set("array_index", c.array_index).set("extend", c.extrapolation == Extrapolation::Linear).set("totvert", c.keyframes.len());
        r.set("flag", 1 | (c.mute as i32) << 4);
        use Interpolation::*;
        let number = |i: Interpolation| [Constant, Linear, Bezier, Back, Bounce, Circ, Cubic, Elastic, Expo, Quad, Quart, Quint, Sine].iter().position(|k| *k == i).unwrap_or(2);
        let handle = |h: HandleType| match h {
            HandleType::Free => 0,
            HandleType::Auto => 1,
            HandleType::Vector => 2,
            HandleType::Aligned => 3,
            HandleType::AutoClamped => 4,
        };
        let keys: Vec<Rec> = c.keyframes.iter().map(|k| {
            let mut b = self.o.rec("BezTriple");
            b.set("vec", [k.handle_left[0], k.handle_left[1] * times, 0.0, k.frame, k.value * times, 0.0, k.handle_right[0], k.handle_right[1] * times, 0.0]);
            b.set("h1", handle(k.handle_left_type)).set("h2", handle(k.handle_right_type)).set("ipo", number(k.interpolation));
            b.set("easing", match k.easing { Easing::Auto => 0, Easing::EaseIn => 1, Easing::EaseOut => 2, Easing::EaseInOut => 3 });
            b
        }).collect();
        let to = self.o.array(&keys);
        r.set("bezt", to);
        let held = (step > 1).then(|| FModifier::Stepped { frame_step: step as f32, frame_offset: self.doc.scene.frame_start as f32 });
        let all = held.iter().chain(&c.modifiers).map(|m| {
            let mut x = self.o.rec("FModifier");
            let (number, d) = match m {
                FModifier::Cycles { mode_before, mode_after, cycles_before, cycles_after } => {
                    let mode = |m: CycleMode| match m { CycleMode::None => 0, CycleMode::Repeat => 1, CycleMode::RepeatOffset => 2, CycleMode::Mirror => 3 };
                    let mut d = self.o.rec("FMod_Cycles");
                    d.set("before_mode", mode(*mode_before)).set("after_mode", mode(*mode_after)).set("before_cycles", *cycles_before).set("after_cycles", *cycles_after);
                    (4, d)
                }
                FModifier::Noise { strength, scale, phase, offset } => {
                    let mut d = self.o.rec("FMod_Noise");
                    d.set("strength", *strength).set("size", *scale).set("phase", *phase).set("offset", *offset);
                    (5, d)
                }
                FModifier::Stepped { frame_step, frame_offset } => {
                    let mut d = self.o.rec("FMod_Stepped");
                    d.set("step_size", *frame_step).set("offset", *frame_offset);
                    (9, d)
                }
            };
            let to = self.o.put(&d);
            x.set("type", number).set("data", to).set("curve", r.address);
            x
        }).collect();
        self.o.list(&mut r, "modifiers", all);
        r
    }

    fn driver(&mut self, d: &Driver, path: &str) -> Option<Rec> {
        let mut variables = vec![];
        for v in &d.variables {
            let mut r = self.o.rec("DriverVar");
            r.set("name", v.name.as_str());
            if v.kind == DriverVarKind::SingleProp {
                let kind = Kind::parse(&v.id_type).ok()?;
                let owner = if kind == Kind::Scene { String::new() } else { v.id.clone() };
                let (to_kind, to_name, rest) = props::resolve(&self.doc, kind, &owner, &v.data_path).ok()?;
                let (side, p) = self.path(to_kind, &to_name, &rest)?;
                // shape keys and nodes are reached through what they belong to
                let p = match side { Side::Own => p, Side::Keys => format!("data.shape_keys.{p}"), Side::Nodes => format!("node_tree.{p}") };
                let p = self.o.text(&p);
                r.set("type", 0).set("num_targets", 1).set("targets[0].id", self.to(to_kind, &to_name)).set("targets[0].rna_path", p).set("targets[0].idtype", code(to_kind));
            } else {
                let channel = ["LOC_X", "LOC_Y", "LOC_Z", "ROT_X", "ROT_Y", "ROT_Z", "SCALE_X", "SCALE_Y", "SCALE_Z", "SCALE_AVG", "ROT_W"].iter().position(|c| *c == v.transform_type).unwrap_or(0);
                let two = v.kind != DriverVarKind::Transforms;
                r.set("type", match v.kind { DriverVarKind::RotationDiff => 1, DriverVarKind::LocDiff => 2, _ => 3 }).set("num_targets", 1 + two as i32);
                for (i, (id, bone)) in [(&v.id, &v.bone), (&v.id2, &v.bone2)].into_iter().take(1 + two as usize).enumerate() {
                    let t = format!("targets[{i}]");
                    r.set(&format!("{t}.id"), self.to(Kind::Object, id)).set(&format!("{t}.pchan_name"), bone.as_str()).set(&format!("{t}.idtype"), code(Kind::Object));
                    r.set(&format!("{t}.transChan"), channel).set(&format!("{t}.flag"), if v.space == Space::Local { 4 } else { 0 });
                }
            }
            variables.push(r);
        }
        let mut r = self.o.rec("ChannelDriver");
        r.set("expression", d.expression.as_str());
        if d.expression.len() > 255 {
            self.lacks("a driver whose formula is longer than Blender allows", &d.data_path);
            return None;
        }
        self.o.list(&mut r, "variables", variables);
        let to = self.o.put(&r);
        let mut c = self.o.rec("FCurve");
        let p = self.o.text(path);
        c.set("driver", to).set("rna_path", p).set("array_index", d.array_index).set("flag", 3 | (d.mute as i32) << 4);
        Some(c)
    }

    /// Genga's Time node is a number that a driver moves.
    fn clocks(&mut self, kind: Kind, name: &str) -> Vec<Rec> {
        let tree = match kind {
            Kind::World => self.doc.worlds.get(name).map(|w| &w.node_tree),
            Kind::NodeGroup => self.doc.node_groups.get(name).map(|w| &w.node_tree),
            _ => self.doc.materials.get(name).map(|m| &m.node_tree),
        };
        let (fps, start) = (self.doc.scene.fps, self.doc.scene.frame_start);
        let all: Vec<Driver> = tree.into_iter().flat_map(|t| t.nodes.iter().map(move |n| (t, n))).filter(|(_, (_, n))| n.kind == "GengaTime").map(|(t, (name, _))| {
            let frames = t.links.iter().any(|l| l.from_node == *name && l.from_socket == "Frame");
            Driver { data_path: format!("nodes[{}].outputs[0].default_value", props::quote(name)), expression: if frames { "frame".into() } else { format!("(frame - {start}) / {fps}") }, ..Default::default() }
        }).collect();
        all.iter().filter_map(|d| self.driver(d, &d.data_path)).collect()
    }
}
