//! Animations as actions. Every clip becomes a muted NLA track with the clip's name on each object
//! it moves; the first clip is also the active action, so it plays right away, and so are others
//! that move other things.

use super::{skeleton::ChannelMap, *};

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Step,
    Linear,
    Cubic,
}
/// Keys of one glTF sampler with N numbers each.
struct Keys<const N: usize> {
    /// seconds, increasing
    times: Vec<f32>,
    values: Vec<[f32; N]>,
    /// arriving and leaving tangents per second, for `Way::Cubic`
    tangents: Vec<[[f32; N]; 2]>,
    way: Way,
}
impl<const N: usize> Keys<N> {
    /// Another number of components per key; `f` gets a value and whether it is a tangent.
    fn map<const M: usize>(&self, f: impl Fn(&[f32; N], bool) -> [f32; M]) -> Keys<M> {
        Keys { times: self.times.clone(), values: self.values.iter().map(|v| f(v, false)).collect(), tangents: self.tangents.iter().map(|t| [f(&t[0], true), f(&t[1], true)]).collect(), way: self.way }
    }
    fn is_constant(&self) -> bool {
        self.values.windows(2).all(|w| (0..N).all(|k| (w[0][k] - w[1][k]).abs() <= 1e-6 * w[0][k].abs().max(1.0))) && self.tangents.iter().flatten().flatten().all(|t| t.abs() < 1e-6)
    }
    fn curves(mut self, path: &str, clock: &Clock) -> Vec<FCurve> {
        if self.is_constant() {
            self.times.truncate(1);
            self.values.truncate(1);
            self.tangents.truncate(1);
        }
        (0..N).map(|k| {
            let mut c = FCurve::new(path, k as u32);
            c.keyframes = self.times.iter().zip(&self.values).enumerate().map(|(i, (t, v))| {
                let (frame, value) = (clock.frame(*t), v[k]);
                let mut key = Keyframe::new(frame, value);
                match self.way {
                    Way::Step => key.interpolation = Interpolation::Constant,
                    Way::Linear => key.interpolation = Interpolation::Linear,
                    Way::Cubic => {
                        let third = |j: Option<&f32>| j.map_or(1.0 / clock.fps, |o| (o - t).abs()) / 3.0;
                        let (before, after) = (third(i.checked_sub(1).and_then(|i| self.times.get(i))), third(self.times.get(i + 1)));
                        let [a, b] = self.tangents[i];
                        key.handle_left = [frame - before * clock.fps, value - a[k] * before];
                        key.handle_right = [frame + after * clock.fps, value + b[k] * after];
                        (key.handle_left_type, key.handle_right_type) = (HandleType::Free, HandleType::Free);
                    }
                }
                key
            }).collect();
            if self.way != Way::Cubic {
                c.update_handles();
            }
            c
        }).collect()
    }
}

/// Seconds of the file to frames of the scene; a clip starts at frame 1.
struct Clock {
    fps: f32,
    start: f32,
}
impl Clock {
    fn frame(&self, t: f32) -> f32 {
        let f = 1.0 + (t - self.start) * self.fps;
        // times are rounded in files: 0.0416667 is frame 2, not 2.0000008
        if (f - f.round()).abs() < 2e-3 { f.round() } else { f }
    }
}

/// What one clip does to one datablock.
type Clip = IndexMap<(Kind, String), Vec<FCurve>>;

/// "/nodes/3/rotation" for both ways to name a target.
fn pointer(target: &Value) -> String {
    match str_of(&target["path"]) {
        "pointer" => str_of(&target["extensions"]["KHR_animation_pointer"]["pointer"]).into(),
        p => index(&target["node"]).map_or(String::new(), |n| format!("/nodes/{n}/{p}")),
    }
}

impl Import<'_> {
    /// Which nodes and materials move: they are built a little differently.
    pub fn find_animated(&mut self) {
        for a in list(&self.f.json["animations"]) {
            for c in list(&a["channels"]) {
                let p = pointer(&c["target"]);
                let mut w = p.split('/').skip(1);
                if let (Some(kind), Some(Ok(i))) = (w.next(), w.next().map(|i| i.parse::<usize>())) {
                    match kind {
                        "nodes" => drop(self.animated_nodes.insert(i)),
                        "materials" => drop(self.animated_materials.insert(i)),
                        _ => {}
                    }
                }
            }
        }
        if let Some(v) = self.vrm {
            self.animated_materials.extend(vrm::changed_materials(&self.f.json, v));
        }
    }

    pub fn build_animations(&mut self) {
        let all = list(&self.f.json["animations"]);
        let mut names: IndexSet<String> = IndexSet::new();
        let mut last = 1.0f32;
        let mut busy: HashSet<(Kind, String)> = HashSet::new();
        for (i, a) in all.iter().enumerate() {
            let wanted = if str_of(&a["name"]).is_empty() { format!("Animation_{i}") } else { clean_name(str_of(&a["name"])) };
            let clip_name = unique_name(&wanted, |n| names.contains(n));
            names.insert(clip_name.clone());
            // Blender counts from frame 1 and writes that as 1/fps seconds
            let ends = self.clip_range(a);
            let clock = Clock { fps: self.fps, start: if ends.0 > 0.0 && ends.0 * self.fps <= 1.01 { ends.0 } else { 0.0 } };
            let end = clock.frame(ends.1).max(2.0);
            let mut clip = Clip::new();
            for c in list(&a["channels"]) {
                let sampler = &a["samplers"][index(&c["sampler"]).unwrap_or(usize::MAX)];
                let p = pointer(&c["target"]);
                if p.is_empty() {
                    continue;
                }
                if let Err(e) = self.channel(&p, sampler, &clock, &mut clip) {
                    self.warn(format!("animation \"{clip_name}\": {e}"));
                }
            }
            // the skeleton gets the plain name
            let first = clip.keys().position(|(k, n)| *k == Kind::Object && self.skeletons.iter().any(|s| s.object == *n)).unwrap_or(0);
            // some files keep one clip per object: then all of them play
            let plays = clip.keys().all(|t| !busy.contains(t));
            for (k, ((kind, target), curves)) in clip.into_iter().enumerate() {
                let name = if k == first { clip_name.clone() } else { format!("{clip_name}.{target}") };
                let action = self.out.doc.add_action(&name, Action { fcurves: curves });
                let Ok(d) = self.out.doc.animation_mut(kind, &target) else { continue };
                if plays {
                    d.action = Some(action.clone());
                    busy.insert((kind, target.clone()));
                }
                d.nla_tracks.push(NlaTrack {
                    name: clip_name.clone(),
                    mute: true,
                    strips: vec![NlaStrip { name: clip_name.clone(), action, frame_start: 1.0, frame_end: end, action_frame_start: 1.0, action_frame_end: end, ..Default::default() }],
                });
                last = last.max(end);
            }
        }
        if !names.is_empty() {
            self.out.info.insert("animations".into(), json!(names));
        }
        let s = self.out.doc.scene_mut();
        s.fps = self.fps;
        if last > 1.0 {
            (s.frame_start, s.frame_end) = (1, last.ceil().min(1e6) as i32);
        }
    }
    fn clip_range(&self, a: &Value) -> (f32, f32) {
        let mut r = (f32::INFINITY, 0.0f32);
        for i in list(&a["samplers"]).iter().filter_map(|s| index(&s["input"])) {
            if let Ok(t) = self.f.floats::<1>(i, [0.0]) {
                t.iter().filter(|t| t[0].is_finite()).for_each(|t| r = (r.0.min(t[0]), r.1.max(t[0])));
            }
        }
        if r.0 > r.1 { (0.0, 0.0) } else { r }
    }

    fn keys<const N: usize>(&self, sampler: &Value) -> Result<Keys<N>> {
        let bad = || Error::invalid("a channel has no keys");
        let times = self.f.floats::<1>(index(&sampler["input"]).ok_or_else(bad)?, [0.0])?;
        let out = self.f.accessor(index(&sampler["output"]).ok_or_else(bad)?)?;
        let way = match str_of(&sampler["interpolation"]) {
            "STEP" => Way::Step,
            "CUBICSPLINE" => Way::Cubic,
            _ => Way::Linear,
        };
        // lists of single numbers (shape key weights) hold N numbers per key
        let values: Vec<[f32; N]> = if out.components == 1 && N > 1 {
            out.floats::<1>(self.f, [0.0])?.chunks_exact(N).map(|c| std::array::from_fn(|k| c[k][0])).collect()
        } else {
            out.floats(self.f, [0.0; N])?
        };
        let per = if way == Way::Cubic { 3 } else { 1 };
        if values.len() < times.len() * per || times.is_empty() {
            return Err(Error::invalid("a channel has fewer values than keys; left out"));
        }
        if values.iter().flatten().any(|v| !v.is_finite()) || times.iter().any(|t| !t[0].is_finite()) {
            return Err(Error::invalid("a channel has impossible values (not a number); left out"));
        }
        let mut k = Keys { times: vec![], values: vec![], tangents: vec![], way };
        for (i, [t]) in times.iter().enumerate() {
            if k.times.last().is_some_and(|l| *t <= *l + 1e-6) {
                continue;
            }
            k.times.push(*t);
            if way == Way::Cubic {
                k.values.push(values[i * 3 + 1]);
                k.tangents.push([values[i * 3], values[i * 3 + 2]]);
            } else {
                k.values.push(values[i]);
            }
        }
        Ok(k)
    }
    fn vectors(&self, sampler: &Value) -> Result<Keys<3>> {
        self.keys(sampler)
    }
    /// Quaternion keys whose straight-line blend is the arc that glTF means.
    fn rotations(&self, sampler: &Value) -> Result<Keys<4>> {
        let k: Keys<4> = self.keys(sampler)?;
        if k.way == Way::Cubic {
            return Ok(k);
        }
        let mut out = Keys { times: vec![], values: vec![], tangents: vec![], way: k.way };
        let mut last: Option<Quat> = None;
        for (t, v) in k.times.iter().zip(&k.values) {
            let mut q = Quat::from_array(*v);
            q = if q.length_squared() > 1e-12 { q.normalize() } else { Quat::IDENTITY };
            if let Some(l) = last {
                if l.dot(q) < 0.0 {
                    q = -q;
                }
                let steps = (l.angle_between(q) / 0.25).ceil();
                if k.way == Way::Linear && steps > 1.0 {
                    let from = *out.times.last().unwrap();
                    for s in 1..steps as usize {
                        let u = s as f32 / steps;
                        out.times.push(from + (t - from) * u);
                        out.values.push(l.slerp(q, u).to_array());
                    }
                }
            }
            last = Some(q);
            out.times.push(*t);
            out.values.push(q.to_array());
        }
        Ok(out)
    }

    fn channel(&mut self, p: &str, sampler: &Value, clock: &Clock, clip: &mut Clip) -> Result<()> {
        let words: Vec<&str> = p.split('/').skip(1).collect();
        let number = |k: usize| words.get(k).and_then(|w| w.parse::<usize>().ok());
        let Some(i) = number(1) else { return Err(Error::unsupported(format!("animating \"{}\"", shorten(p)))) };
        let mut put = |kind: Kind, name: &str, curves: Vec<FCurve>| clip.entry((kind, name.to_string())).or_default().extend(curves);
        match (words[0], &words[2..]) {
            // motion files: the x position of these nodes is how strong a face shows
            ("nodes", ["translation"]) if self.vrm == Some(vrm::Version::Motion) && vrm::expression_nodes(&self.f.json).contains_key(&i) => {
                let name = &vrm::expression_nodes(&self.f.json)[&i];
                if let Some(s) = self.skeletons.first() {
                    put(Kind::Object, &s.object, self.vectors(sampler)?.map(|v, _| [v[0]]).curves(&format!("expressions[\"{name}\"]"), clock));
                }
            }
            ("nodes", [what @ ("translation" | "rotation" | "scale")]) => {
                let Some((object, prefix, map)) = self.carrier(i) else { return Ok(()) };
                let curves = match *what {
                    "translation" => {
                        let k = self.vectors(sampler)?.map(|v, tangent| (if tangent { map.linear * Vec3::from(*v) } else { map.location(Vec3::from(*v)) }).to_array());
                        k.curves(&format!("{prefix}location"), clock)
                    }
                    "rotation" => {
                        let k = self.rotations(sampler)?.map(|v, _| {
                            let q = map.rotation(Quat::from_array(*v));
                            [q.w, q.x, q.y, q.z]
                        });
                        k.curves(&format!("{prefix}rotation_quaternion"), clock)
                    }
                    _ => self.vectors(sampler)?.map(|v, _| map.scaling(Vec3::from(*v)).to_array()).curves(&format!("{prefix}scale"), clock),
                };
                // a skeleton where every bone has its place and size keyed at rest is hard to edit
                let still = if *what == "scale" { 1.0 } else { 0.0 };
                if !prefix.is_empty() && *what != "rotation" && curves.iter().all(|c| c.keyframes.len() == 1 && (c.keyframes[0].value - still).abs() < 1e-5) && self.nodes_at_rest(i, what) {
                    return Ok(());
                }
                put(Kind::Object, &object, curves);
            }
            ("nodes", ["weights", rest @ ..]) => {
                let Some(node) = self.nodes.get(i) else { return Ok(()) };
                let only = rest.first().and_then(|w| w.parse::<usize>().ok());
                let shows = node.shows.clone();
                let Some(first) = shows.first() else { return Ok(()) };
                let names: Vec<String> = self.out.doc.mesh_of(first)?.shape_keys.iter().skip(1).map(|k| k.name.clone()).collect();
                let count = if only.is_some() { 1 } else { names.len() };
                for (k, values) in self.weight_keys(sampler, count)?.into_iter().enumerate() {
                    let Some(name) = names.get(only.unwrap_or(k)) else { continue };
                    for o in &shows {
                        put(Kind::Object, o, values.map(|v, _| *v).curves(&format!("shape_keys[\"{name}\"]"), clock));
                    }
                }
            }
            ("materials", what) => {
                let (key, n) = match what {
                    ["pbrMetallicRoughness", "baseColorFactor"] => ("color", 4),
                    ["emissiveFactor"] => ("emission", 3),
                    ["pbrMetallicRoughness", "metallicFactor"] => ("metallic", 1),
                    ["pbrMetallicRoughness", "roughnessFactor"] => ("roughness", 1),
                    ["extensions", "KHR_materials_emissive_strength", "emissiveStrength"] => ("emission strength", 1),
                    [.., "KHR_texture_transform", "offset" | "scale" | "rotation"] => ("uv", 0),
                    _ => return Err(Error::unsupported(format!("animating \"{}\"", shorten(p)))),
                };
                let targets = self.material_paths.get(&(i, key)).cloned().unwrap_or_default();
                match n {
                    0 => return self.moving_texture(i, &words, sampler, clock, clip),
                    1 => {
                        for (m, path) in &targets {
                            put(Kind::Material, m, self.keys::<1>(sampler)?.curves(path, clock));
                        }
                    }
                    _ => {
                        let k: Keys<4> = self.keys(sampler)?;
                        for (m, path) in &targets {
                            put(Kind::Material, m, k.map(|v, tangent| [v[0], v[1], v[2], if tangent { 0.0 } else { 1.0 }]).curves(path, clock));
                        }
                        if n == 4 {
                            for (m, path) in self.material_paths.get(&(i, "alpha")).cloned().unwrap_or_default() {
                                put(Kind::Material, &m, k.map(|v, _| [v[3]]).curves(&path, clock));
                            }
                        }
                    }
                }
            }
            _ => return Err(Error::unsupported(format!("animating \"{}\"", shorten(p)))),
        }
        Ok(())
    }
    /// Texture offsets, rotation and scale live in Mapping nodes, with another origin than in glTF.
    fn moving_texture(&mut self, material: usize, words: &[&str], sampler: &Value, clock: &Clock, clip: &mut Clip) -> Result<()> {
        // which picture: the Mapping node was named after it
        let slot = words[words.len() - 4];
        let label = texture_label(slot);
        let j = words[2..words.len() - 1].iter().fold(&self.f.json["materials"][material], |v, w| &v[*w]);
        let (o, r, s): ([f32; 2], f32, [f32; 2]) = (nums(&j["offset"]).unwrap_or([0.0; 2]), num(&j["rotation"], 0.0), nums(&j["scale"]).unwrap_or([1.0; 2]));
        let what = *words.last().unwrap();
        for (m, path) in self.material_paths.get(&(material, "uv")).cloned().unwrap_or_default() {
            let doc = &self.out.doc;
            let tree = &doc.material(&m)?.node_tree;
            let node = path.split('"').nth(1).unwrap_or("");
            let feeds = tree.links.iter().filter(|l| l.from_node == node).any(|l| tree.nodes[&l.to_node].label == label);
            if !feeds {
                continue;
            }
            let at = |what: &str, v: &[f32; 2]| match what {
                "offset" => material::texture_transform(*v, r, s),
                "rotation" => material::texture_transform(o, v[0], s),
                _ => material::texture_transform(o, r, *v),
            };
            let zero = at(what, &[0.0; 2]);
            let k: Keys<2> = if what == "rotation" { self.keys::<1>(sampler)?.map(|v, _| [v[0], 0.0]) } else { self.keys(sampler)? };
            let diff = |a: [f32; 3], b: [f32; 3], tangent: bool| if tangent { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] } else { a };
            let location = k.map(|v, t| diff([at(what, v).0[0], at(what, v).0[1], 0.0], [zero.0[0], zero.0[1], 0.0], t));
            let out = clip.entry((Kind::Material, m.clone())).or_default();
            out.extend(location.curves(&format!("{path}.inputs[\"Location\"].default_value"), clock));
            match what {
                "rotation" => out.extend(k.map(|v, _| [0.0, 0.0, v[0]]).curves(&format!("{path}.inputs[\"Rotation\"].default_value"), clock)),
                "scale" => out.extend(k.map(|v, t| [v[0], v[1], if t { 0.0 } else { 1.0 }]).curves(&format!("{path}.inputs[\"Scale\"].default_value"), clock)),
                _ => {}
            }
        }
        Ok(())
    }
    fn weight_keys(&self, sampler: &Value, count: usize) -> Result<Vec<Keys<1>>> {
        let bad = || Error::invalid("a channel has no keys");
        let times = self.f.floats::<1>(index(&sampler["input"]).ok_or_else(bad)?, [0.0])?;
        let v = self.f.floats::<1>(index(&sampler["output"]).ok_or_else(bad)?, [0.0])?;
        let way = match str_of(&sampler["interpolation"]) {
            "STEP" => Way::Step,
            "CUBICSPLINE" => Way::Cubic,
            _ => Way::Linear,
        };
        let per = if way == Way::Cubic { 3 } else { 1 };
        if count == 0 {
            return Ok(vec![]);
        }
        // count per key: the file's own, which should be `count`
        let have = v.len() / (times.len() * per).max(1);
        if have == 0 || v.iter().chain(&times).any(|x| !x[0].is_finite()) || times.windows(2).any(|w| w[1][0] <= w[0][0]) {
            return Err(Error::invalid("the keys of a shape key channel make no sense; left out"));
        }
        Ok((0..count.min(have)).map(|k| Keys {
            times: times.iter().map(|t| t[0]).collect(),
            values: (0..times.len()).map(|i| v[(i * per + per / 2) * have + k]).collect(),
            tangents: if way == Way::Cubic { (0..times.len()).map(|i| [v[i * 3 * have + k], v[(i * 3 + 2) * have + k]]).collect() } else { vec![] },
            way,
        }).collect())
    }

    /// The object (and bone prefix) that a node's transform channels go to.
    fn carrier(&self, n: usize) -> Option<(String, String, ChannelMap)> {
        let node = self.nodes.get(n)?;
        if let Some((k, b)) = self.bone(n) {
            return Some((self.skeletons[k].object.clone(), format!("pose.bones[\"{}\"].", b.name), b.map));
        }
        let q = self.axes.q;
        let swap = if node.post == Quat::IDENTITY { Mat3::from_cols(Vec3::X, Vec3::Z, Vec3::Y) } else { Mat3::IDENTITY };
        let map = ChannelMap { linear: self.axes.turn * self.axes.scale, offset: Vec3::ZERO, left: q, right: q.inverse() * node.post, scale: swap };
        Some((node.object.clone()?, String::new(), map))
    }
    fn nodes_at_rest(&self, n: usize, what: &str) -> bool {
        let Some((k, b)) = self.bone(n) else { return false };
        let pose = self.out.doc.object(&self.skeletons[k].object).ok().and_then(|o| o.pose.bones.get(&b.name));
        pose.is_none_or(|p| if what == "scale" { p.scale.abs_diff_eq(Vec3::ONE, 1e-4) } else { p.location.abs_diff_eq(Vec3::ZERO, 1e-5) })
    }
}

/// The label that `Import::pbr` gives the picture of a texture slot.
fn texture_label(slot: &str) -> &'static str {
    match slot {
        "baseColorTexture" | "diffuseTexture" => "Base Color",
        "metallicRoughnessTexture" => "Metallic",
        "normalTexture" => "Normal",
        "occlusionTexture" => "Occlusion",
        "emissiveTexture" => "Emission",
        "clearcoatTexture" => "Coat Weight",
        "transmissionTexture" => "Transmission Weight",
        "specularTexture" => "Specular IOR Level",
        "specularColorTexture" => "Specular Tint",
        "sheenColorTexture" => "Sheen Tint",
        _ => "",
    }
}
