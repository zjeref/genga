//! [`Doc`]: one open file. Everything is a named datablock in an ordered map.

use crate::*;
use std::{path::PathBuf, sync::Arc};

macro_rules! doc {
    ($($kind:ident, $field:ident: $ty:ty, $get:ident, $get_mut:ident, $add:ident, $label:literal;)*) => {
        /// One open file. Cloning is cheap (shared data): keep clones as undo steps, hand clones to
        /// background renders.
        #[derive(Clone, Debug, Default)]
        pub struct Doc {
            pub scene: Arc<Scene>,
            $(pub $field: IndexMap<String, Arc<$ty>>,)*
            /// where it was loaded from / saved to; relative paths in the file start here
            pub path: Option<PathBuf>,
            /// what the user (or a script) is working on; not saved
            pub selection: Selection,
            /// how it was made: steps, versions, recipes
            pub history: Arc<History>,
        }

        /// The datablock collections of a [`Doc`].
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Kind { Scene, $($kind,)* }
        impl Kind {
            pub const ALL: &'static [Kind] = &[$(Kind::$kind,)*];
            /// name used in files and paths: "objects", "materials"...
            pub fn plural(self) -> &'static str {
                match self { Kind::Scene => "scene", $(Kind::$kind => stringify!($field),)* }
            }
            pub fn label(self) -> &'static str {
                match self { Kind::Scene => "scene", $(Kind::$kind => $label,)* }
            }
            /// Accepts "objects", "object", "OBJECT".
            pub fn parse(s: &str) -> Result<Kind> {
                let l = s.trim().to_lowercase();
                Kind::ALL.iter().chain(&[Kind::Scene]).copied()
                    .find(|k| k.plural() == l || k.label() == l || k.label().replace(' ', "_") == l || k.plural().strip_suffix('s') == Some(&*l))
                    .ok_or_else(|| Error::not_found("datablock type", s, Kind::ALL.iter().map(|k| k.plural()).chain(["scene"])))
            }
        }

        impl Doc {
            $(
                pub fn $get(&self, name: &str) -> Result<&Arc<$ty>> {
                    self.$field.get(name).ok_or_else(|| Error::not_found($label, name, self.$field.keys().map(|k| &**k)))
                }
                /// Copy-on-write access.
                pub fn $get_mut(&mut self, name: &str) -> Result<&mut $ty> {
                    if !self.$field.contains_key(name) {
                        return Err(self.$get(name).unwrap_err());
                    }
                    Ok(Arc::make_mut(self.$field.get_mut(name).unwrap()))
                }
                /// Store under `name`, or `name.001`... when taken. Returns the name used.
                pub fn $add(&mut self, name: &str, v: impl Into<Arc<$ty>>) -> String {
                    let n = unique_name(if name.is_empty() { $label } else { name }, |n| self.$field.contains_key(n));
                    self.$field.insert(n.clone(), v.into());
                    n
                }
            )*
            pub fn names(&self, kind: Kind) -> Vec<&str> {
                match kind { Kind::Scene => vec![&*self.scene.name], $(Kind::$kind => self.$field.keys().map(|k| &**k).collect(),)* }
            }
            pub fn contains(&self, kind: Kind, name: &str) -> bool {
                match kind { Kind::Scene => true, $(Kind::$kind => self.$field.contains_key(name),)* }
            }
            /// A datablock as JSON, every field present.
            pub fn to_value(&self, kind: Kind, name: &str) -> Result<Value> {
                Ok(match kind { Kind::Scene => serde_json::to_value(&*self.scene)?, $(Kind::$kind => serde_json::to_value(&**self.$get(name)?)?,)* })
            }
            /// Replace a datablock from JSON (missing fields get defaults).
            pub fn set_value(&mut self, kind: Kind, name: &str, v: Value) -> Result<()> {
                match kind {
                    Kind::Scene => self.scene = Arc::new(serde_json::from_value(v)?),
                    $(Kind::$kind => { let b = serde_json::from_value::<$ty>(v)?; self.$field.insert(name.into(), Arc::new(b)); })*
                }
                Ok(())
            }
            /// Take a datablock out without touching references; see [`Doc::remove`].
            pub fn detach(&mut self, kind: Kind, name: &str) -> bool {
                match kind { Kind::Scene => false, $(Kind::$kind => self.$field.shift_remove(name).is_some(),)* }
            }
            fn rename_key(&mut self, kind: Kind, old: &str, new: &str) {
                match kind {
                    Kind::Scene => Arc::make_mut(&mut self.scene).name = new.into(),
                    $(Kind::$kind => if let Some((i, _, v)) = self.$field.shift_remove_full(old) { self.$field.shift_insert(i, new.into(), v); })*
                }
            }
            /// Call `f` on every reference to another datablock, in every datablock. Setting a
            /// reference to `None` removes it. Only datablocks where something changed are copied.
            pub fn visit_refs(&mut self, f: &mut dyn FnMut(Kind, &mut Option<String>)) {
                let mut s = (*self.scene).clone();
                if track(&mut s, f) { self.scene = Arc::new(s); }
                $(for v in self.$field.values_mut() {
                    let mut c = (**v).clone();
                    if track(&mut c, f) { *v = Arc::new(c); }
                })*
            }
        }
    };
}
doc! {
    Object, objects: Object, object, object_mut, add_object, "object";
    Mesh, meshes: Mesh, mesh, mesh_mut, add_mesh, "mesh";
    Curve, curves: Curve, curve, curve_mut, add_curve, "curve";
    Text, texts: TextData, text, text_mut, add_text, "text";
    Light, lights: Light, light, light_mut, add_light, "light";
    Camera, cameras: Camera, camera, camera_mut, add_camera, "camera";
    Armature, armatures: Armature, armature, armature_mut, add_armature, "armature";
    Material, materials: Material, material, material_mut, add_material, "material";
    NodeGroup, node_groups: NodeGroup, node_group, node_group_mut, add_node_group, "node group";
    World, worlds: World, world, world_mut, add_world, "world";
    Image, images: Image, image, image_mut, add_image, "image";
    Sound, sounds: Sound, sound, sound_mut, add_sound, "sound";
    Action, actions: Action, action, action_mut, add_action, "action";
    Collection, collections: Collection, collection, collection_mut, add_collection, "collection";
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub active: Option<String>,
    pub objects: IndexSet<String>,
    pub mode: Mode,
    /// pose and armature edit mode, on the active armature
    pub active_bone: Option<String>,
    pub bones: IndexSet<String>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Mode {
    #[default]
    Object,
    Edit,
    Pose,
    Sculpt,
    VertexPaint,
    WeightPaint,
}

/// "Cube" -> "Cube", or "Cube.001", "Cube.002"... if taken.
pub fn unique_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.into();
    }
    let stem = match base.rsplit_once('.') {
        Some((s, n)) if n.len() >= 3 && !s.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => s,
        _ => base,
    };
    let name = |i: u64| format!("{stem}.{i:03}");
    if let Some(n) = (1..64).map(name).find(|n| !taken(n)) {
        return n;
    }
    // thousands with one name, numbered without gaps: find the end by doubling and halving
    let (mut used, mut free) = (63, 126);
    while taken(&name(free)) {
        (used, free) = (free, free * 2);
    }
    while free - used > 1 {
        let mid = (used + free) / 2;
        *if taken(&name(mid)) { &mut used } else { &mut free } = mid;
    }
    name(free)
}

/// [`unique_name`] for many names in a row: remembers the last number per stem.
fn count_up(kind: Kind, base: &str, numbers: &mut std::collections::HashMap<(Kind, String), u32>, taken: impl Fn(&str) -> bool) -> String {
    let stem = match base.rsplit_once('.') {
        Some((s, n)) if n.len() >= 3 && !s.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => s,
        _ => base,
    };
    let i = numbers.entry((kind, stem.to_string())).or_insert(0);
    loop {
        *i += 1;
        let n = format!("{stem}.{i:03}");
        if !taken(&n) {
            return n;
        }
    }
}

impl Doc {
    /// Blender's start-up file: a cube, a light and a camera.
    pub fn startup() -> Doc {
        let mut d = Doc::empty();
        d.add_material("Material", Material::default());
        let mut cube = Primitive::Cube { size: 2.0 }.build();
        cube.materials = vec![Some("Material".into())];
        d.add_mesh("Cube", cube);
        d.add_object("Cube", Object::new(ObjectData::Mesh("Cube".into())));
        d.add_light("Light", Light { energy: 1000.0, ..Light::new(LightKind::Point) });
        d.add_object("Light", Object { location: vec3(4.076, 1.005, 5.904), rotation_euler: vec3(0.6503, 0.0552, 1.8664), ..Object::new(ObjectData::Light("Light".into())) });
        d.add_camera("Camera", Camera { clip_end: 100.0, ..Default::default() });
        let cam = Object { location: vec3(7.359, -6.926, 4.958), rotation_euler: vec3(1.1093, 0.0, 0.8149), ..Object::new(ObjectData::Camera("Camera".into())) };
        d.add_object("Camera", cam);
        d.scene_mut().camera = Some("Camera".into());
        d.selection.active = Some("Cube".into());
        d.selection.objects.insert("Cube".into());
        d
    }
    /// No objects, grey world.
    pub fn empty() -> Doc {
        let mut d = Doc::default();
        d.add_world("World", World::default());
        d.scene_mut().world = Some("World".into());
        d
    }
    pub fn scene_mut(&mut self) -> &mut Scene {
        Arc::make_mut(&mut self.scene)
    }
    /// Folder that relative paths in this file start from, as a whole path: other programs work in other folders.
    pub fn base_dir(&self) -> PathBuf {
        let dir = self.path.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf()).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| ".".into());
        std::path::absolute(&dir).unwrap_or(dir)
    }
    pub fn resolve_path(&self, p: &str) -> PathBuf {
        self.base_dir().join(p.strip_prefix("//").unwrap_or(p))
    }

    /// Mesh of a mesh object.
    pub fn mesh_of(&self, object: &str) -> Result<&Arc<Mesh>> {
        match &self.object(object)?.data {
            ObjectData::Mesh(m) => self.mesh(m),
            o => Err(Error::invalid(format!("\"{object}\" is a {} object, not a mesh", o.type_name()))),
        }
    }
    /// Mutable mesh of an object. The caller edits geometry, so the primitive recipe is dropped.
    pub fn mesh_of_mut(&mut self, object: &str) -> Result<&mut Mesh> {
        self.mesh_of(object)?;
        let ObjectData::Mesh(m) = &self.objects[object].data else { unreachable!() };
        let m = m.clone();
        let m = self.mesh_mut(&m)?;
        m.touch();
        Ok(m)
    }
    pub fn children_of<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.objects.iter().filter(move |(_, o)| o.parent.as_deref() == Some(name)).map(|(n, _)| &**n)
    }
    /// The object and everything parented below it.
    pub fn with_descendants(&self, name: &str) -> Vec<String> {
        let mut out = vec![name.to_string()];
        let mut i = 0;
        while i < out.len() {
            let more: Vec<String> = self.children_of(&out[i]).filter(|c| !out.iter().any(|o| o == c)).map(String::from).collect();
            out.extend(more);
            i += 1;
        }
        out
    }
    /// Collections that contain the object directly.
    pub fn collections_of<'a>(&'a self, object: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.collections.iter().filter(move |(_, c)| c.objects.iter().any(|o| o == object)).map(|(n, _)| &**n)
    }
    /// All objects of a collection and its children.
    pub fn collection_objects(&self, name: &str) -> Vec<String> {
        let (mut out, mut todo, mut seen) = (IndexSet::new(), vec![name.to_string()], IndexSet::new());
        while let Some(n) = todo.pop() {
            if !seen.insert(n.clone()) {
                continue;
            }
            if let Some(c) = self.collections.get(&n) {
                out.extend(c.objects.iter().cloned());
                todo.extend(c.children.iter().cloned());
            }
        }
        out.into_iter().collect()
    }

    /// Rename and fix every reference. Returns the name actually used.
    pub fn rename(&mut self, kind: Kind, old: &str, new: &str) -> Result<String> {
        if !self.contains(kind, old) {
            return Err(Error::not_found(kind.label(), old, self.names(kind)));
        }
        if new.is_empty() {
            return Err(Error::invalid("a name cannot be empty"));
        }
        if old == new {
            return Ok(new.into());
        }
        let new = unique_name(new, |n| self.contains(kind, n) && kind != Kind::Scene);
        self.rename_key(kind, old, &new);
        if kind != Kind::Scene {
            self.visit_refs(&mut |k, r| {
                if k == kind && r.as_deref() == Some(old) {
                    *r = Some(new.clone());
                }
            });
        }
        if kind == Kind::Object {
            let s = &mut self.selection;
            if s.active.as_deref() == Some(old) {
                s.active = Some(new.clone());
            }
            if s.objects.shift_remove(old) {
                s.objects.insert(new.clone());
            }
        }
        Ok(new)
    }

    /// Delete a datablock and every reference to it. Objects whose data goes away are deleted too.
    /// Children of a deleted object stay where they are only if the caller re-parents them first.
    pub fn remove(&mut self, kind: Kind, name: &str) -> Result<()> {
        if !self.detach(kind, name) {
            return Err(Error::not_found(kind.label(), name, self.names(kind)));
        }
        self.visit_refs(&mut |k, r| {
            if k == kind && r.as_deref() == Some(name) {
                *r = None;
            }
        });
        if kind == Kind::Object {
            self.selection.objects.shift_remove(name);
            if self.selection.active.as_deref() == Some(name) {
                self.selection.active = None;
                self.selection.mode = Mode::Object;
            }
        }
        if matches!(kind, Kind::Mesh | Kind::Curve | Kind::Text | Kind::Light | Kind::Camera | Kind::Armature) {
            let dead: Vec<String> = self.objects.iter().filter(|(_, o)| o.data.name() == Some("")).map(|(n, _)| n.clone()).collect();
            for d in dead {
                self.remove(Kind::Object, &d)?;
            }
        }
        Ok(())
    }

    /// Names of datablocks nothing refers to (objects, collections and the scene count as used).
    pub fn orphans(&self) -> Vec<(Kind, String)> {
        let mut used: IndexSet<(Kind, String)> = IndexSet::new();
        self.clone().visit_refs(&mut |k, r| {
            if let Some(r) = r {
                used.insert((k, r.clone()));
            }
        });
        Kind::ALL
            .iter()
            .filter(|k| !matches!(k, Kind::Object | Kind::Collection))
            .flat_map(|k| self.names(*k).into_iter().map(|n| (*k, n.to_string())))
            .filter(|b| !used.contains(b))
            .collect()
    }
    /// Drop orphans until none are left; returns how many.
    pub fn purge(&mut self) -> usize {
        let mut n = 0;
        loop {
            let o = self.orphans();
            if o.is_empty() {
                return n;
            }
            n += o.len();
            for (k, name) in o {
                self.detach(k, &name);
            }
        }
    }
    /// References that point at nothing: ("objects.Cube", kind, missing name).
    pub fn broken_refs(&self) -> Vec<(Kind, String)> {
        let mut out = vec![];
        self.clone().visit_refs(&mut |k, r| {
            if let Some(n) = r {
                if !n.is_empty() && !self.contains(k, n) {
                    out.push((k, n.clone()));
                }
            }
        });
        out
    }

    /// Bring another file's datablocks in, renaming on clashes. Returns old -> new object names.
    pub fn append(&mut self, other: &Doc) -> IndexMap<String, String> {
        let mut o = other.clone();
        // 1. rename inside the copy until nothing clashes with us
        for k in Kind::ALL {
            let names: Vec<String> = o.names(*k).into_iter().map(String::from).collect();
            for n in names {
                if self.contains(*k, &n) {
                    let new = unique_name(&n, |x| self.contains(*k, x) || o.contains(*k, x));
                    o.rename(*k, &n, &new).expect("name exists");
                }
            }
        }
        let map = other.objects.keys().cloned().zip(o.objects.keys().cloned()).collect();
        // 2. move everything over
        self.objects.extend(o.objects);
        self.meshes.extend(o.meshes);
        self.curves.extend(o.curves);
        self.texts.extend(o.texts);
        self.lights.extend(o.lights);
        self.cameras.extend(o.cameras);
        self.armatures.extend(o.armatures);
        self.materials.extend(o.materials);
        self.node_groups.extend(o.node_groups);
        self.worlds.extend(o.worlds);
        self.images.extend(o.images);
        self.sounds.extend(o.sounds);
        self.actions.extend(o.actions);
        self.collections.extend(o.collections);
        map
    }

    /// Copy objects `times` times, into the same collections. Their data and actions are copied too
    /// unless `linked`; materials and images stay shared. References among the copied objects
    /// (parents, targets) point to the copies. Returns old -> new names for each copy.
    pub fn duplicate(&mut self, objects: &[String], linked: bool, times: usize) -> Result<Vec<IndexMap<String, String>>> {
        objects.iter().try_for_each(|n| self.object(n).map(drop))?;
        let mut numbers = std::collections::HashMap::new();
        let mut out = vec![];
        for _ in 0..times {
            let map: IndexMap<String, String> = objects.iter().map(|n| (n.clone(), count_up(Kind::Object, n, &mut numbers, |x| self.objects.contains_key(x)))).collect();
            let mut remap = |k: Kind, r: &mut Option<String>| {
                if let (Kind::Object, Some(new)) = (k, r.as_ref().and_then(|r| map.get(r))) {
                    *r = Some(new.clone());
                }
            };
            for (old, new) in &map {
                let mut o = (*self.objects[old]).clone();
                if !linked {
                    macro_rules! copy {
                        ($n:expr, $field:ident, $kind:expr) => {{
                            let mut d = self.$field[&**$n].clone();
                            let name = count_up($kind, $n, &mut numbers, |x| self.$field.contains_key(x));
                            let mut c = (*d).clone();
                            if track(&mut c, &mut remap) {
                                d = Arc::new(c);
                            }
                            self.$field.insert(name.clone(), d);
                            *$n = name;
                        }};
                    }
                    match &mut o.data {
                        ObjectData::Empty => {}
                        ObjectData::Mesh(n) => copy!(n, meshes, Kind::Mesh),
                        ObjectData::Curve(n) => copy!(n, curves, Kind::Curve),
                        ObjectData::Font(n) => copy!(n, texts, Kind::Text),
                        ObjectData::Light(n) => copy!(n, lights, Kind::Light),
                        ObjectData::Camera(n) => copy!(n, cameras, Kind::Camera),
                        ObjectData::Armature(n) => copy!(n, armatures, Kind::Armature),
                    }
                    if let Some((a, act)) = o.animation.action.as_ref().and_then(|a| Some((a.clone(), self.actions.get(a)?.clone()))) {
                        o.animation.action = Some(self.add_action(&a, act));
                    }
                }
                o.refs(&mut remap);
                self.objects.insert(new.clone(), Arc::new(o));
            }
            for c in self.collections.values_mut().filter(|c| c.objects.iter().any(|o| map.contains_key(o))) {
                let more: Vec<String> = c.objects.iter().filter_map(|o| map.get(o).cloned()).collect();
                Arc::make_mut(c).objects.extend(more);
            }
            out.push(map);
        }
        Ok(out)
    }

    pub fn animation(&self, kind: Kind, name: &str) -> Result<&AnimData> {
        Ok(match kind {
            Kind::Object => &self.object(name)?.animation,
            Kind::Curve => &self.curve(name)?.animation,
            Kind::Text => &self.text(name)?.animation,
            Kind::Light => &self.light(name)?.animation,
            Kind::Camera => &self.camera(name)?.animation,
            Kind::Material => &self.material(name)?.animation,
            Kind::World => &self.world(name)?.animation,
            Kind::Scene => &self.scene.animation,
            k => return Err(Error::invalid(format!("a {} cannot be animated", k.label()))),
        })
    }
    pub fn animation_mut(&mut self, kind: Kind, name: &str) -> Result<&mut AnimData> {
        self.animation(kind, name)?;
        Ok(match kind {
            Kind::Object => &mut self.object_mut(name)?.animation,
            Kind::Curve => &mut self.curve_mut(name)?.animation,
            Kind::Text => &mut self.text_mut(name)?.animation,
            Kind::Light => &mut self.light_mut(name)?.animation,
            Kind::Camera => &mut self.camera_mut(name)?.animation,
            Kind::Material => &mut self.material_mut(name)?.animation,
            Kind::World => &mut self.world_mut(name)?.animation,
            _ => &mut self.scene_mut().animation,
        })
    }
    /// The datablock's action, made on demand ("CubeAction").
    pub fn ensure_action(&mut self, kind: Kind, name: &str) -> Result<&mut Action> {
        let have = self.animation(kind, name)?.action.clone().filter(|a| self.actions.contains_key(a));
        let a = match have {
            Some(a) => a,
            None => {
                let base = if kind == Kind::Scene { "Scene" } else { name };
                let a = self.add_action(&format!("{base}Action"), Action::default());
                self.animation_mut(kind, name)?.action = Some(a.clone());
                a
            }
        };
        self.action_mut(&a)
    }
    /// Key `values` at a frame. The path is checked against the datablock first.
    pub fn key(&mut self, kind: Kind, name: &str, path: &str, frame: f32, values: &[f32], interpolation: Interpolation) -> Result<()> {
        let have = props::get_numbers(self, kind, name, path)?;
        if have.len() != values.len() {
            return Err(Error::invalid(format!("{path} has {} component(s), got {} values", have.len(), values.len())));
        }
        self.ensure_action(kind, name)?.key(path, frame, values, interpolation);
        Ok(())
    }
    /// Key whatever value the property has right now (what pressing I does).
    pub fn key_current(&mut self, kind: Kind, name: &str, path: &str, frame: f32, interpolation: Interpolation) -> Result<()> {
        let v = props::get_numbers(self, kind, name, path)?;
        self.ensure_action(kind, name)?.key(path, frame, &v, interpolation);
        Ok(())
    }
}

// ---------------------------------------------------------------- references

/// Datablocks that mention other datablocks.
trait Refs {
    fn refs(&mut self, _f: &mut dyn FnMut(Kind, &mut Option<String>)) {}
}
fn track<T: Refs>(t: &mut T, f: &mut dyn FnMut(Kind, &mut Option<String>)) -> bool {
    let mut changed = false;
    t.refs(&mut |k, r| {
        let before = r.clone();
        f(k, r);
        changed |= *r != before;
    });
    changed
}
type F<'a> = &'a mut dyn FnMut(Kind, &mut Option<String>);

/// A plain `String` reference; empty means none.
fn name_ref(k: Kind, s: &mut String, f: F) {
    if s.is_empty() {
        return;
    }
    let mut o = Some(std::mem::take(s));
    f(k, &mut o);
    *s = o.unwrap_or_default();
}
fn opt_ref(k: Kind, s: &mut Option<String>, f: F) {
    if s.is_some() {
        f(k, s);
    }
}
fn list_ref(k: Kind, v: &mut Vec<String>, f: F) {
    v.retain_mut(|s| {
        name_ref(k, s, f);
        !s.is_empty()
    });
}
fn anim_refs(a: &mut AnimData, f: F) {
    opt_ref(Kind::Action, &mut a.action, f);
    for t in &mut a.nla_tracks {
        t.strips.retain_mut(|s| {
            name_ref(Kind::Action, &mut s.action, f);
            !s.action.is_empty()
        });
    }
    for v in a.drivers.iter_mut().flat_map(|d| &mut d.variables) {
        if v.kind != DriverVarKind::SingleProp {
            name_ref(Kind::Object, &mut v.id, f);
            name_ref(Kind::Object, &mut v.id2, f);
        } else if let Ok(k) = Kind::parse(&v.id_type) {
            name_ref(k, &mut v.id, f);
        }
    }
}
fn tree_refs(t: &mut NodeTree, f: F) {
    for n in t.nodes.values_mut() {
        for (key, k) in [("image", Kind::Image), ("node_tree", Kind::NodeGroup)] {
            if let Some(Value::String(s)) = n.props.get_mut(key) {
                let before = s.clone();
                name_ref(k, s, f);
                if s.is_empty() && !before.is_empty() {
                    n.props.insert(key.into(), Value::Null);
                }
            }
        }
    }
}
fn constraint_refs(cs: &mut [Constraint], f: F) {
    for t in cs.iter_mut().flat_map(|c| c.kind.target_mut()) {
        opt_ref(Kind::Object, t, f);
    }
}

impl Refs for Object {
    fn refs(&mut self, f: F) {
        let k = match &self.data {
            ObjectData::Empty => None,
            ObjectData::Mesh(_) => Some(Kind::Mesh),
            ObjectData::Curve(_) => Some(Kind::Curve),
            ObjectData::Font(_) => Some(Kind::Text),
            ObjectData::Light(_) => Some(Kind::Light),
            ObjectData::Camera(_) => Some(Kind::Camera),
            ObjectData::Armature(_) => Some(Kind::Armature),
        };
        if let (Some(k), Some(n)) = (k, self.data.name_mut()) {
            name_ref(k, n, f);
        }
        let had_parent = self.parent.is_some();
        opt_ref(Kind::Object, &mut self.parent, f);
        if had_parent && self.parent.is_none() {
            self.parent_bone = None;
            self.matrix_parent_inverse = Mat4::IDENTITY;
        }
        for m in &mut self.materials {
            opt_ref(Kind::Material, m, f);
        }
        for m in &mut self.modifiers {
            for o in m.kind.object_refs_mut() {
                opt_ref(Kind::Object, o, f);
            }
            match &mut m.kind {
                ModifierKind::Scatter { collection, .. } => opt_ref(Kind::Collection, collection, f),
                ModifierKind::Displace { texture, .. } => opt_ref(Kind::Image, &mut texture.image, f),
                ModifierKind::Clay(c) => c.materials_mut().into_iter().for_each(|m| opt_ref(Kind::Material, m, f)),
                _ => {}
            }
        }
        constraint_refs(&mut self.constraints, f);
        for b in self.pose.bones.values_mut() {
            constraint_refs(&mut b.constraints, f);
        }
        opt_ref(Kind::Collection, &mut self.instance_collection, f);
        for p in &mut self.particle_systems {
            opt_ref(Kind::Object, &mut p.instance_object, f);
            opt_ref(Kind::Material, &mut p.material, f);
        }
        anim_refs(&mut self.animation, f);
    }
}
impl Refs for Mesh {
    fn refs(&mut self, f: F) {
        for m in &mut self.materials {
            opt_ref(Kind::Material, m, f);
        }
    }
}
impl Refs for Curve {
    fn refs(&mut self, f: F) {
        opt_ref(Kind::Object, &mut self.bevel_object, f);
        opt_ref(Kind::Object, &mut self.taper_object, f);
        for m in &mut self.materials {
            opt_ref(Kind::Material, m, f);
        }
        anim_refs(&mut self.animation, f);
    }
}
impl Refs for TextData {
    fn refs(&mut self, f: F) {
        for m in &mut self.materials {
            opt_ref(Kind::Material, m, f);
        }
        anim_refs(&mut self.animation, f);
    }
}
impl Refs for Light {
    fn refs(&mut self, f: F) {
        anim_refs(&mut self.animation, f);
    }
}
impl Refs for Camera {
    fn refs(&mut self, f: F) {
        opt_ref(Kind::Object, &mut self.dof.focus_object, f);
        anim_refs(&mut self.animation, f);
    }
}
impl Refs for Armature {
    fn refs(&mut self, f: F) {
        for e in self.expressions.values_mut() {
            e.shape_keys.retain_mut(|b| {
                name_ref(Kind::Object, &mut b.object, f);
                !b.object.is_empty()
            });
            e.materials.retain_mut(|b| {
                name_ref(Kind::Material, &mut b.material, f);
                !b.material.is_empty()
            });
        }
    }
}
impl Refs for Material {
    fn refs(&mut self, f: F) {
        tree_refs(&mut self.node_tree, f);
        anim_refs(&mut self.animation, f);
    }
}
impl Refs for NodeGroup {
    fn refs(&mut self, f: F) {
        tree_refs(&mut self.node_tree, f);
    }
}
impl Refs for World {
    fn refs(&mut self, f: F) {
        tree_refs(&mut self.node_tree, f);
        anim_refs(&mut self.animation, f);
    }
}
impl Refs for Image {}
impl Refs for Sound {}
impl Refs for Action {}
impl Refs for Collection {
    fn refs(&mut self, f: F) {
        list_ref(Kind::Object, &mut self.objects, f);
        list_ref(Kind::Collection, &mut self.children, f);
    }
}
impl Refs for Scene {
    fn refs(&mut self, f: F) {
        opt_ref(Kind::Object, &mut self.camera, f);
        opt_ref(Kind::World, &mut self.world, f);
        for m in &mut self.markers {
            opt_ref(Kind::Object, &mut m.camera, f);
        }
        self.world_cuts.retain_mut(|c| {
            name_ref(Kind::World, &mut c.world, f);
            !c.world.is_empty()
        });
        self.strips.retain_mut(|s| match &mut s.kind {
            StripKind::Sound { sound, .. } => {
                name_ref(Kind::Sound, sound, f);
                !sound.is_empty()
            }
            StripKind::Image { image, .. } => {
                name_ref(Kind::Image, image, f);
                !image.is_empty()
            }
            _ => true,
        });
        anim_refs(&mut self.animation, f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_count_up() {
        let mut d = Doc::empty();
        assert_eq!(d.add_object("Cube", Object::default()), "Cube");
        assert_eq!(d.add_object("Cube", Object::default()), "Cube.001");
        assert_eq!(d.add_object("Cube.001", Object::default()), "Cube.002");
        assert_eq!(d.add_object("v1.5", Object::default()), "v1.5");
        assert_eq!(d.add_object("v1.5", Object::default()), "v1.5.001");
        for i in 3..1300 {
            assert_eq!(d.add_object("Cube", Object::default()), format!("Cube.{i:03}"));
        }
    }
    #[test]
    fn rename_follows_references_and_keeps_order() {
        let mut d = Doc::startup();
        let child = Object { parent: Some("Cube".into()), modifiers: vec![Modifier::new(ModifierKind::Boolean { operation: BooleanOp::Union, object: Some("Cube".into()) })], ..Default::default() };
        d.add_object("Child", child);
        d.rename(Kind::Object, "Cube", "Box").unwrap();
        assert_eq!(d.object("Child").unwrap().parent.as_deref(), Some("Box"));
        assert_eq!(d.object("Child").unwrap().modifiers[0].kind.object_refs(), ["Box"]);
        assert_eq!(d.names(Kind::Object), ["Box", "Light", "Camera", "Child"]);
        d.rename(Kind::Material, "Material", "Red").unwrap();
        assert_eq!(d.mesh("Cube").unwrap().materials, [Some("Red".into())]);
        assert!(d.broken_refs().is_empty());
        assert!(d.rename(Kind::Object, "Bax", "x").unwrap_err().to_string().contains("did you mean \"Box\""));
    }
    #[test]
    fn removing_cleans_up() {
        let mut d = Doc::startup();
        d.add_collection("Set", Collection { objects: vec!["Cube".into(), "Light".into()], ..Default::default() });
        d.remove(Kind::Object, "Cube").unwrap();
        assert_eq!(d.collection("Set").unwrap().objects, ["Light"]);
        assert_eq!(d.selection.active, None);
        d.remove(Kind::Object, "Camera").unwrap();
        assert_eq!(d.scene.camera, None);
        assert_eq!(d.purge(), 3, "cube mesh, its material, camera data");
        // removing data removes its users
        d.remove(Kind::Light, "Light").unwrap();
        assert!(d.objects.is_empty());
        assert!(d.broken_refs().is_empty());
    }
    #[test]
    fn clones_share_until_written() {
        let a = Doc::startup();
        let mut b = a.clone();
        b.object_mut("Cube").unwrap().location.x = 5.0;
        assert_eq!(a.object("Cube").unwrap().location.x, 0.0);
        assert!(Arc::ptr_eq(a.mesh("Cube").unwrap(), b.mesh("Cube").unwrap()));
    }
    #[test]
    fn append_renames_clashes() {
        let mut a = Doc::startup();
        let map = a.append(&Doc::startup());
        assert_eq!(map["Cube"], "Cube.001");
        assert_eq!(a.object("Cube.001").unwrap().data, ObjectData::Mesh("Cube.001".into()));
        assert_eq!(a.mesh("Cube.001").unwrap().materials, [Some("Material.001".into())]);
        assert!(a.broken_refs().is_empty());
    }
    #[test]
    fn copies_refer_to_each_other() {
        let mut d = Doc::startup();
        d.add_object("Hat", Object { parent: Some("Cube".into()), ..Default::default() });
        d.key(Kind::Object, "Cube", "location", 1.0, &[0.0; 3], Interpolation::Linear).unwrap();
        d.add_collection("Set", Collection { objects: vec!["Cube".into()], ..Default::default() });
        let m = d.duplicate(&["Cube".into(), "Hat".into()], false, 2).unwrap();
        assert_eq!((&*m[0]["Cube"], &*m[1]["Cube"], &*m[1]["Hat"]), ("Cube.001", "Cube.002", "Hat.002"));
        assert_eq!(d.object("Hat.002").unwrap().parent.as_deref(), Some("Cube.002"));
        assert_eq!(d.object("Hat").unwrap().parent.as_deref(), Some("Cube"));
        assert_ne!(d.object("Cube.001").unwrap().data, d.object("Cube").unwrap().data);
        assert_ne!(d.object("Cube.001").unwrap().animation.action, d.object("Cube").unwrap().animation.action);
        assert_eq!(d.collection("Set").unwrap().objects, ["Cube", "Cube.001", "Cube.002"]);
        let m = d.duplicate(&["Cube".into()], true, 1).unwrap();
        assert_eq!(d.object(&m[0]["Cube"]).unwrap().data, d.object("Cube").unwrap().data);
        assert!(d.broken_refs().is_empty());
    }
    #[test]
    fn keys_make_an_action() {
        let mut d = Doc::startup();
        d.key(Kind::Object, "Cube", "location", 1.0, &[0.0, 0.0, 0.0], Interpolation::Linear).unwrap();
        d.key(Kind::Object, "Cube", "location", 11.0, &[0.0, 0.0, 5.0], Interpolation::Linear).unwrap();
        let a = d.object("Cube").unwrap().animation.action.clone().unwrap();
        assert_eq!(d.action(&a).unwrap().curve("location", 2).unwrap().eval(6.0), 2.5);
        assert!(d.key(Kind::Object, "Cube", "locatoin", 1.0, &[0.0], Interpolation::Linear).unwrap_err().to_string().contains("location"));
    }
}
