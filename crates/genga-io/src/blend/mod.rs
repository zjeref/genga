//! .blend files of Blender 2.80 and newer.
//!
//! Written from the description that every .blend file carries of itself, from the public notes on
//! the block format, and from files made with Blender; not from Blender's source code.

mod anim;
mod data;
mod fields;
pub mod file;
mod limits;
mod mesh;
mod nodes;
mod normals;
mod rig;
mod write;

pub use write::export;

use crate::{ImportOptions, Imported};
use file::{At, File};
use genga_core::*;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

struct Import<'a> {
    f: &'a File,
    path: &'a Path,
    doc: Doc,
    warnings: Vec<String>,
    /// things Genga lacks, and which objects or materials have them
    missing: BTreeMap<String, Vec<String>>,
    /// place in the old memory -> name in the document
    names: HashMap<u64, String>,
    /// actions by place and slot
    actions: HashMap<(u64, i64), String>,
    /// inputs (false) and outputs (true) of node groups: identifier in the file -> name
    group_sockets: HashMap<(u64, bool), HashMap<String, String>>,
    /// actions whose curves went into another one, and that one
    merged: Vec<(String, String)>,
    /// bytes that may still be made out of what the file holds; see [`Import::spend`]
    left: usize,
    /// the scene's own limit for subdivision: on the screen, in pictures
    simplify: Option<[u32; 2]>,
}

/// "OBCube" -> "Cube"
fn id_name(x: &At) -> String {
    let n = x.sub("id").text("name");
    let n: String = n.chars().skip(2).collect();
    if n.is_empty() { "Unnamed".into() } else { n }
}

pub fn import(path: &Path, o: &ImportOptions) -> Result<Imported> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > file::MOST as u64) {
        return Err(Error::unsupported(format!(".blend files larger than {} GB", file::MOST >> 30)));
    }
    let f = File::parse(crate::read_file(path)?)?;
    let mut i = Import { f: &f, path, doc: Doc::empty(), warnings: vec![], missing: BTreeMap::new(), names: HashMap::new(), actions: HashMap::new(), group_sockets: HashMap::new(), left: f.size().saturating_mul(4).saturating_add(64 << 20), simplify: None, merged: vec![] };
    i.doc.worlds.clear();
    i.doc.scene_mut().world = None;
    i.everything()?;
    i.limit();
    if o.scale > 0.0 && o.scale != 1.0 {
        i.resize(o.scale);
    }
    let mut warnings = i.warnings;
    warnings.extend(listed(i.missing));
    let mut info = serde_json::Map::new();
    let v = f.version;
    info.insert("generator".into(), json!(format!("Blender {}.{}", v / 100, v % 100)));
    Ok(Imported { doc: i.doc, warnings, info })
}

/// "a soft body, which Genga cannot: "Cloth", "Flag" and 3 more"
fn listed(missing: BTreeMap<String, Vec<String>>) -> impl Iterator<Item = String> {
    missing.into_iter().map(|(what, mut who)| {
        who.dedup();
        let more = who.len().saturating_sub(4);
        who.truncate(4);
        let who = who.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(", ");
        format!("{what}: {who}{}", if more > 0 { format!(" and {more} more") } else { String::new() })
    })
}

impl<'a> Import<'a> {
    fn warn(&mut self, w: String) {
        if self.warnings.len() < 60 && !self.warnings.contains(&w) {
            self.warnings.push(w);
        }
    }
    /// Call before making `bytes` out of a count or a pointer in the file. A good file never asks for
    /// much more than it holds; a damaged one may ask for anything.
    fn spend(&mut self, bytes: usize) -> bool {
        let ok = bytes <= self.left;
        if ok {
            self.left -= bytes;
        } else {
            self.warn("the file asks for far more data than it holds: it is damaged, and parts were left out".into());
        }
        ok
    }
    /// The same for something many things have: one line lists them all.
    fn lacks(&mut self, what: impl Into<String>, who: &str) {
        self.missing.entry(what.into()).or_default().push(who.into());
    }

    fn everything(&mut self) -> Result<()> {
        let f = self.f;
        let scenes: Vec<At> = f.blocks.iter().filter(|b| &b.code == b"SC\0\0").filter_map(|b| f.open(b)).collect();
        let current = f.blocks.iter().find(|b| &b.code == b"GLOB").and_then(|b| f.open(b)).and_then(|g| g.to("curscene"));
        let Some(scene) = current.filter(|s| s.kind() == "Scene").or(scenes.first().copied()) else {
            return self.library();
        };
        if scenes.len() > 1 {
            let others: Vec<String> = scenes.iter().filter(|s| **s != scene).map(id_name).collect();
            self.warn(format!("the file has {} scenes; only \"{}\" was opened (not {})", scenes.len(), id_name(&scene), others.join(", ")));
        }
        if f.version < 280 {
            self.warn("the file is older than Blender 2.80; open and save it in a newer Blender for the best result".into());
        }

        // ---- which objects, in the order of the collections
        let mut tree = Tree::default();
        match scene.to("master_collection") {
            Some(root) => tree.walk(f, scene.address("master_collection"), &root),
            None => scene.list("base").iter().for_each(|b| tree.add(b.address("object"))),
        }
        let in_scene = tree.objects.len();
        // and what those refer to: parents, targets, instanced collections...
        let mut n = 0;
        while n < tree.objects.len() {
            if let Some((_, ob)) = f.datablock(tree.objects[n]) {
                self.refer(&ob, &mut tree);
            }
            n += 1;
        }
        let mut found: Vec<(u64, At<'a>)> = vec![];
        let mut linked = vec![];
        let members: HashSet<u64> = tree.collections.iter().flat_map(|(_, c)| collection_objects(c)).collect();
        let nested: HashSet<u64> = tree.collections.iter().flat_map(|(_, c)| collection_children(c)).collect();
        for (k, &a) in tree.objects.iter().enumerate() {
            match f.datablock(a) {
                Some((code, ob)) if &code == b"OB" => {
                    let name = unique_name(&id_name(&ob), |n| self.doc.objects.contains_key(n));
                    let hidden = k >= in_scene && !members.contains(&a);
                    self.doc.add_object(&name, Object { hide_viewport: hidden, hide_render: hidden, ..Default::default() });
                    self.names.insert(a, name);
                    found.push((a, ob));
                }
                Some((_, x)) => linked.push(id_name(&x)),
                None => {}
            }
        }
        self.linked(linked);

        // ---- collections
        for (a, c) in &tree.collections {
            let n = self.doc.add_collection(&id_name(c), Collection::default());
            self.names.insert(*a, n);
        }
        for (a, c) in &tree.collections {
            let objects = self.named(&collection_objects(c));
            let children = self.named(&collection_children(c));
            let hidden = !tree.shown.contains(a) && !nested.contains(a);
            let v = Collection { objects, children, hide_viewport: hidden || c.on("flag", 1), hide_render: hidden || c.on("flag", 8), instance_offset: c.vec3("dupli_ofs") };
            *self.doc.collection_mut(&self.names[a].clone())? = v;
        }

        // ---- the objects themselves
        for (a, ob) in &found {
            let name = self.names[a].clone();
            self.object(ob, &name);
        }
        self.view_layer(&scene);
        self.scene(&scene);
        self.scene_animation(&scene);
        for (a, ob) in &found {
            let name = self.names[a].clone();
            self.object_animation(ob, &name);
        }
        self.loose_actions();
        self.dead_ends();
        Ok(())
    }

    /// A file without a scene: bring in every object.
    fn library(&mut self) -> Result<()> {
        let f = self.f;
        let all: Vec<(u64, At)> = f.blocks.iter().filter(|b| &b.code == b"OB\0\0").filter_map(|b| Some((b.address, f.open(b)?))).collect();
        if all.is_empty() {
            return Err(Error::invalid("the .blend file has no scene and no objects"));
        }
        for (a, ob) in &all {
            let n = self.doc.add_object(&id_name(ob), Object::default());
            self.names.insert(*a, n);
        }
        for (a, ob) in &all {
            let n = self.names[a].clone();
            self.object(ob, &n);
            self.object_animation(ob, &n);
        }
        Ok(())
    }

    fn linked(&mut self, names: Vec<String>) {
        if names.is_empty() {
            return;
        }
        let files: Vec<String> = self.f.blocks.iter().filter(|b| &b.code == b"LI\0\0").filter_map(|b| self.f.open(b)).map(|l| if l.has("name") { l.text("name") } else { l.text("filepath") }).collect();
        let n = names.len();
        self.warn(format!("{n} thing{} linked from other files could not be brought over ({}): in Blender use File > External Data > Make Local or append them, and save", if n == 1 { "" } else { "s" }, files.join(", ")));
    }

    fn named(&self, places: &[u64]) -> Vec<String> {
        places.iter().filter_map(|a| self.names.get(a).cloned()).collect()
    }
    fn name_at(&self, x: &At, field: &str) -> Option<String> {
        self.names.get(&x.address(field)).cloned()
    }

    /// Adds everything that an object needs to `tree`.
    fn refer(&self, ob: &At, tree: &mut Tree<'a>) {
        let f = self.f;
        let mut seek = |x: &At| {
            for (field, a) in x.pointers() {
                if matches!(field, "next" | "prev" | "proxy" | "proxy_group" | "proxy_from" | "newid" | "orig_id") {
                    continue;
                }
                match f.datablock(a) {
                    Some((code, _)) if &code == b"OB" => tree.add(a),
                    Some((code, c)) if &code == b"GR" => tree.hidden(f, a, &c),
                    _ => {}
                }
            }
        };
        seek(ob);
        for m in ob.list("modifiers") {
            if rig::modifier_type(m.sub("modifier").int("type")).is_some() {
                seek(&m);
            }
        }
        let pose = ob.to("pose").map_or(vec![], |p| p.list("chanbase"));
        for c in ob.list("constraints").into_iter().chain(pose.iter().flat_map(|p| p.list("constraints"))) {
            if let Some(d) = c.to("data") {
                seek(&d);
                d.list("targets").iter().for_each(&mut seek);
            }
        }
        for p in ob.list("particlesystem") {
            if let Some(p) = p.to("part") {
                seek(&p);
            }
        }
        if let Some(d) = ob.to("data") {
            seek(&d);
            if let Some(d) = d.try_sub("dof") {
                seek(&d);
            }
        }
        let owners = [Some(*ob), ob.to("data"), ob.to("data").and_then(|d| d.to("key"))];
        for d in owners.iter().flatten().filter_map(|x| x.to("adt")).flat_map(|a| a.list("drivers")).filter_map(|c| c.to("driver")) {
            for v in d.list("variables") {
                v.subs("targets").iter().take(v.int("num_targets").max(0) as usize).for_each(&mut seek);
            }
        }
    }

    fn resize(&mut self, s: f32) {
        let n = self.doc.add_object("Import Scale", Object { scale: Vec3::splat(s), ..Default::default() });
        let roots: Vec<String> = self.doc.objects.iter().filter(|(k, o)| o.parent.is_none() && **k != n).map(|(k, _)| k.clone()).collect();
        for r in roots {
            if let Ok(o) = self.doc.object_mut(&r) {
                o.parent = Some(n.clone());
            }
        }
    }

    /// What the outliner's eyes and check boxes say.
    fn view_layer(&mut self, scene: &At) {
        let Some(layer) = scene.list("view_layers").into_iter().next() else {
            // before 2.80: twenty layers, some of them on. What is in a group must not be hidden by
            // itself, else its instances are hidden too; the group already is.
            let on = scene.int("lay");
            let grouped: HashSet<String> = self.doc.collections.values().flat_map(|c| c.objects.iter().cloned()).collect();
            let mut seen = vec![];
            for b in scene.list("base") {
                let Some(name) = self.name_at(&b, "object") else { continue };
                match (b.int("lay") & on != 0, grouped.contains(&name)) {
                    (true, true) => seen.push(name),
                    (false, false) => {
                        let o = self.doc.object_mut(&name).expect("just added");
                        (o.hide_viewport, o.hide_render) = (true, true);
                    }
                    _ => {}
                }
            }
            if !seen.is_empty() {
                self.doc.add_collection("Layers", Collection { objects: seen, ..Default::default() });
            }
            return;
        };
        for b in layer.list("object_bases") {
            if let Some(o) = self.name_at(&b, "object").filter(|_| b.on("flag", 256)) {
                self.doc.object_mut(&o).expect("just added").hide_viewport = true;
            }
        }
        let mut open = layer.list("layer_collections");
        while let Some(l) = open.pop() {
            open.extend(l.list("layer_collections"));
            let Some(c) = self.name_at(&l, "collection") else { continue };
            let c = self.doc.collection_mut(&c).expect("just added");
            c.hide_viewport |= l.on("flag", 16 | 128);
            c.hide_render |= l.on("flag", 16);
            if l.on("flag", 32) {
                for o in c.objects.clone() {
                    self.doc.object_mut(&o).expect("just added").is_holdout = true;
                }
            }
        }
    }
}

/// The addresses in a linked list of members that point to `field`.
fn members(list: &At, name: &str, field: &str) -> Vec<u64> {
    list.list(name).iter().map(|m| m.address(field)).filter(|a| *a != 0).collect()
}
fn collection_objects(c: &At) -> Vec<u64> {
    members(c, "gobject", "ob")
}
fn collection_children(c: &At) -> Vec<u64> {
    members(c, "children", "collection")
}

#[derive(Default)]
struct Tree<'a> {
    objects: Vec<u64>,
    known: HashSet<u64>,
    collections: Vec<(u64, At<'a>)>,
    /// collections that belong to the scene; the others are only there to be instanced
    shown: HashSet<u64>,
}
impl<'a> Tree<'a> {
    fn add(&mut self, a: u64) {
        if a != 0 && self.known.insert(a) {
            self.objects.push(a);
        }
    }
    /// The scene's own collection: its objects are in no collection of the document.
    fn walk(&mut self, f: &'a File, address: u64, root: &At<'a>) {
        collection_objects(root).into_iter().for_each(|a| self.add(a));
        self.known.insert(address);
        let mut open: Vec<u64> = collection_children(root);
        open.reverse();
        while let Some(a) = open.pop() {
            if !self.known.insert(a) {
                continue;
            }
            if let Some((_, c)) = f.datablock(a).filter(|c| &c.0 == b"GR") {
                collection_objects(&c).into_iter().for_each(|a| self.add(a));
                self.collections.push((a, c));
                self.shown.insert(a);
                open.extend(collection_children(&c).into_iter().rev());
            }
        }
    }
    /// A collection that something instances.
    fn hidden(&mut self, f: &'a File, address: u64, c: &At<'a>) {
        let mut open = vec![(address, *c)];
        while let Some((a, c)) = open.pop() {
            if self.known.insert(a) {
                self.collections.push((a, c));
                collection_objects(&c).into_iter().for_each(|a| self.add(a));
                open.extend(collection_children(&c).into_iter().filter_map(|a| f.datablock(a).filter(|c| &c.0 == b"GR").map(|c| (a, c.1))));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use genga_eval::{Evaluator, Quality};

    fn sample() -> Imported {
        import(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/blend/sample.blend")), &ImportOptions::default()).unwrap()
    }
    fn close(a: Vec3, b: [f32; 3]) {
        assert!(a.abs_diff_eq(Vec3::from_array(b), 1e-3), "{a} is not {b:?}");
    }

    /// The numbers are what Blender 5.3 says about the same file.
    #[test]
    fn everything_of_a_small_scene() {
        let r = sample();
        let d = &r.doc;
        assert!(d.broken_refs().is_empty(), "{:?}", d.broken_refs());
        assert_eq!((d.scene.frame_start, d.scene.frame_end, d.scene.render.resolution_x, d.scene.render.engine), (3, 40, 640, Engine::Path));
        assert_eq!(d.scene.camera.as_deref(), Some("Cam"));
        let m = d.mesh_of("Box").unwrap();
        m.validate().unwrap();
        assert_eq!((m.vert_count(), m.face_count(), m.uv_maps[0].name.as_str()), (8, 6, "UVMap"));
        assert_eq!(m.uv_maps[0].data[5], vec2(0.25, 1.0 / 6.0));
        assert_eq!((m.edge_crease[2], m.edge_seam[1], m.edge_sharp[3]), (0.5, 1, 1));
        assert_eq!(m.face_smooth.iter().map(|s| *s as u32).sum::<u32>(), 1);
        assert_eq!(m.deform.of(1), [VertWeight { group: 0, weight: 0.25 }, VertWeight { group: 1, weight: 1.0 }]);
        let o = d.object("Box").unwrap();
        assert!(matches!(o.modifiers[0].kind, ModifierKind::Array { count: 3, .. }) && matches!(o.modifiers[1].kind, ModifierKind::Subsurf { levels: 1, render_levels: 2, .. }));

        // ---- the material: picture x colour, through a group, into the base colour
        let t = &d.material("Paint").unwrap().node_tree;
        let bsdf = t.find("ShaderNodeBsdfPrincipled").unwrap().0;
        let into = |node: &str, socket: &str| t.input_link(node, socket).unwrap_or_else(|| panic!("nothing goes into {node} {socket}"));
        let group = into(bsdf, "Base Color");
        assert_eq!((group.from_socket.as_str(), t.nodes[&group.from_node].prop_str("node_tree")), ("Out", "Tint"));
        let mix = into(&group.from_node, "In");
        let node = &t.nodes[&mix.from_node];
        assert_eq!((mix.from_socket.as_str(), node.prop_str("blend_type"), node.inputs["B"].as_rgba()), ("Result", "MULTIPLY", [1.0, 0.5, 0.25, 1.0]));
        assert_eq!(node.inputs["Factor"].as_f32(), 0.75);
        let picture = &t.nodes[&into(&mix.from_node, "A").from_node];
        assert_eq!(crate::image_kind(&d.images[picture.prop_str("image")].packed), Some("png"));
        let inner = &d.node_group("Tint").unwrap().node_tree;
        assert_eq!(inner.links.len(), 2);
        assert!((t.find("ShaderNodeValToRGB").unwrap().1.props["color_ramp"]["elements"][1]["position"].as_f64().unwrap() - 0.6).abs() < 1e-6);

        // ---- in motion
        let mut e = Evaluator::new();
        let s = e.eval(d, 10.0, Quality::Viewport);
        assert!(e.warnings().is_empty(), "{:?}", e.warnings());
        let at = |n: &str| Vec3::from(s.objects[n].matrix_world.translation);
        close(at("Box"), [2.127, 2.0, 3.0]);
        close(at("Skin"), [0.2361, 0.222, 1.054]);
        close(at("Copy"), [7.0, 0.0, 4.0]);
        let mesh = |n: &str| s.objects[n].mesh.clone().unwrap();
        assert_eq!(mesh("Box").vert_count(), 78);
        close(mesh("Box").positions[7], [0.75, 0.75, 1.0845]);
        close(s.objects["Skin"].matrix_world.transform_point3(mesh("Skin").positions[7]), [3.8652, 1.7306, 4.5079]);
        assert_eq!(s.instances.iter().filter(|i| i.transform.translation.x > 6.9).count(), 1, "the instanced collection shows once");
    }

    /// Wrong bytes anywhere in the data: an error or a warning, never a crash.
    #[test]
    fn damaged_files() {
        let f = File::parse(include_bytes!("sample.blend").to_vec()).unwrap();
        let (good, numbers) = f.whole_numbers();
        let end = good.windows(4).rposition(|w| w == b"DNA1").unwrap();
        let path = std::env::temp_dir().join(format!("genga-fuzz-{}.blend", std::process::id()));
        let mut fuzz = crate::fuzz::Fuzz::new(400);
        for round in 0..fuzz.rounds {
            let mut b = good.to_vec();
            let pick = |r: &mut Rng, n: usize| (r.next_u32() % n as u32) as usize;
            for _ in 0..1 + pick(&mut fuzz.rng, 12) {
                match round % 4 {
                    0 => b.truncate(12 + pick(&mut fuzz.rng, good.len())),
                    1 => {
                        // numbers of structs, which lead somewhere more often than any byte does
                        let at = numbers[pick(&mut fuzz.rng, numbers.len())].1.clone();
                        for i in at {
                            b[i] = fuzz.rng.next_u32() as u8;
                        }
                    }
                    2 => {
                        // a pointer that leads to another place
                        let (from, to) = (pick(&mut fuzz.rng, end / 8 - 1) * 8, pick(&mut fuzz.rng, end / 8 - 1) * 8);
                        b.copy_within(from..from + 8, to);
                    }
                    _ => {
                        let at = pick(&mut fuzz.rng, end);
                        b[at] = fuzz.rng.next_u32() as u8;
                    }
                }
            }
            std::fs::write(&path, &b).unwrap();
            fuzz.run(&format!("round {round}"), &path, |p| {
                let Ok(r) = import(p, &ImportOptions::default()) else { return };
                let mut d = r.doc;
                d.meshes.values().for_each(|m| m.validate().unwrap());
                assert!(d.broken_refs().is_empty(), "{:?}", d.broken_refs());
                // size has its own test; here only the kind of thing matters
                for o in d.objects.values_mut() {
                    for m in &mut std::sync::Arc::make_mut(o).modifiers {
                        match &mut m.kind {
                            ModifierKind::Array { count, .. } => *count = (*count).min(3),
                            ModifierKind::Subsurf { levels, .. } => *levels = (*levels).min(2),
                            _ => {}
                        }
                    }
                }
                d.curves.values_mut().for_each(|c| std::sync::Arc::make_mut(c).resolution_u = 4);
                Evaluator::new().eval(&d, 10.0, Quality::Viewport);
            });
        }
        std::fs::remove_file(&path).ok();
        fuzz.finish();
    }
}
