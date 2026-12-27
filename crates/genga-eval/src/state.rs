//! All values of one evaluated frame, and how each of them is computed from the others.

use crate::{
    Quality, animate,
    copies::copies,
    constraints::{self, Fk, Frame, Targets, split},
    geometry::{Geom, Input, Recipe, Source},
    graph::{Compiled, Graph, Id, Node},
    pose::{bone_target, solve_unit},
    once,
    rig::Rig,
};
use genga_core::{props::Set, *};
use genga_geo::curve::Path;
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    sync::{Arc, OnceLock},
};

pub(crate) struct CurveData {
    pub curve: Arc<Curve>,
    path: OnceLock<Arc<Path>>,
}
impl CurveData {
    pub fn new(curve: Arc<Curve>) -> Arc<CurveData> {
        Arc::new(CurveData { curve, path: OnceLock::new() })
    }
    fn path(&self) -> Arc<Path> {
        once(&self.path, || Path::of(&self.curve, 0)).clone()
    }
}

/// One thing an object draws besides itself.
#[derive(Clone)]
pub(crate) struct Copy {
    pub mesh: Arc<RenderMesh>,
    pub place: Affine3A,
    /// `place` is in the world, not in the space of the object that made it
    pub in_world: bool,
    pub materials: Arc<[Option<String>]>,
    pub visibility: Visibility,
    pub color: [f32; 4],
    pub random: f32,
    pub pass_index: i32,
    pub display_type: DisplayType,
    pub particle_age: f32,
    /// particles: metres per frame
    pub step: Vec3,
    pub faces_camera: bool,
}
#[derive(Default)]
pub(crate) struct Copies {
    pub items: Vec<Copy>,
    pub lights: Vec<(Arc<Light>, Affine3A)>,
}

#[derive(Clone)]
pub(crate) struct State {
    pub frame: f32,
    pub quality: Quality,
    /// without rigid body physics: what the animation alone says
    pub no_bodies: bool,
    /// everything was computed once
    pub ready: bool,
    /// nodes whose datablock changed since
    pub pending: Vec<Id>,
    pub objs: Vec<Arc<Object>>,
    pub xf: Vec<Affine3A>,
    pub pose: Vec<Option<Arc<[Affine3A]>>>,
    /// armatures that are evaluated in units: bones as far as they are done
    pub raw: HashMap<u32, Vec<Affine3A>>,
    pub geom: Vec<Option<Arc<Geom>>>,
    pub copies: Vec<Option<Arc<Copies>>>,
    pub curves: Vec<Arc<CurveData>>,
    pub texts: Vec<Arc<TextData>>,
    pub lights: Vec<Arc<Light>>,
    pub cameras: Vec<Arc<Camera>>,
    pub materials: Vec<Arc<Material>>,
    pub worlds: Vec<Arc<World>>,
    pub scene: Arc<Scene>,
    /// where rigid bodies fell to
    pub bodies: Arc<IndexMap<Arc<str>, Affine3A>>,
    pub warnings: BTreeMap<Id, Vec<String>>,
}

pub(crate) enum Out {
    /// a datablock that only passes changes on
    Source,
    Obj(Arc<Object>),
    Xf(Affine3A),
    Pose(Arc<[Affine3A]>),
    Unit(Vec<(u32, Affine3A)>),
    Copies(Option<Arc<Copies>>),
    Curve(Arc<Curve>),
    Text(Arc<TextData>),
    Light(Arc<Light>),
    Camera(Arc<Camera>),
    Material(Arc<Material>),
    World(Arc<World>),
    Scene(Arc<Scene>),
}

/// What evaluation reads besides the state.
#[derive(Clone, std::marker::Copy)]
pub(crate) struct Cx<'a> {
    pub doc: &'a Doc,
    pub g: &'a Graph,
}

impl State {
    pub fn new(doc: &Doc, quality: Quality, no_bodies: bool) -> State {
        let n = doc.objects.len();
        State {
            frame: f32::NAN,
            quality,
            no_bodies,
            ready: false,
            pending: vec![],
            objs: doc.objects.values().cloned().collect(),
            xf: vec![Affine3A::IDENTITY; n],
            pose: vec![None; n],
            raw: HashMap::new(),
            geom: vec![None; n],
            copies: vec![None; n],
            curves: doc.curves.values().map(|c| CurveData::new(c.clone())).collect(),
            texts: doc.texts.values().cloned().collect(),
            lights: doc.lights.values().cloned().collect(),
            cameras: doc.cameras.values().cloned().collect(),
            materials: doc.materials.values().cloned().collect(),
            worlds: doc.worlds.values().cloned().collect(),
            scene: doc.scene.clone(),
            bodies: Default::default(),
            warnings: BTreeMap::new(),
        }
    }
    /// Store a result; did it change anything?
    pub fn put(&mut self, g: &Graph, id: Id, out: Out) -> bool {
        fn swap<T>(slot: &mut Arc<T>, new: Arc<T>) -> bool {
            let changed = !Arc::ptr_eq(slot, &new);
            *slot = new;
            changed
        }
        match (g.node(id), out) {
            (Node::Obj(i), Out::Obj(o)) => swap(&mut self.objs[i as usize], o),
            (Node::Xf(i), Out::Xf(m)) => std::mem::replace(&mut self.xf[i as usize], m) != m,
            (Node::Pose(i), Out::Pose(p)) => {
                let slot = &mut self.pose[i as usize];
                if slot.as_ref().is_some_and(|old| *old == p) {
                    return false;
                }
                *slot = Some(p);
                true
            }
            (Node::Unit(o, _), Out::Unit(bones)) => {
                let n = g.rigs[o as usize].as_ref().map_or(0, |r| r.bones.len());
                let raw = self.raw.entry(o).or_insert_with(|| vec![Affine3A::IDENTITY; n]);
                bones.into_iter().fold(false, |c, (b, m)| std::mem::replace(&mut raw[b as usize], m) != m || c)
            }
            (Node::Copies(i), Out::Copies(c)) => {
                let slot = &mut self.copies[i as usize];
                let changed = slot.is_some() || c.is_some();
                *slot = c;
                changed
            }
            (Node::Curve(i), Out::Curve(c)) => {
                let changed = !Arc::ptr_eq(&self.curves[i as usize].curve, &c);
                if changed {
                    self.curves[i as usize] = CurveData::new(c);
                }
                changed
            }
            (Node::Text(i), Out::Text(t)) => swap(&mut self.texts[i as usize], t),
            (Node::Light(i), Out::Light(t)) => swap(&mut self.lights[i as usize], t),
            (Node::Camera(i), Out::Camera(t)) => swap(&mut self.cameras[i as usize], t),
            (Node::Material(i), Out::Material(t)) => swap(&mut self.materials[i as usize], t),
            (Node::World(i), Out::World(t)) => swap(&mut self.worlds[i as usize], t),
            (Node::Scene, Out::Scene(t)) => swap(&mut self.scene, t),
            _ => true,
        }
    }
    pub fn put_geom(&mut self, i: u32, new: Option<Arc<Geom>>) -> bool {
        let slot = &mut self.geom[i as usize];
        let changed = slot.as_ref().map(Arc::as_ptr) != new.as_ref().map(Arc::as_ptr);
        *slot = new;
        changed
    }
}

/// The state as one node may see it: dependencies that were cut to break a circle give what the
/// document says without any animation, so that results never depend on what was evaluated before.
#[derive(Clone, std::marker::Copy)]
pub(crate) struct Look<'a> {
    pub cx: Cx<'a>,
    pub st: &'a State,
    pub user: Id,
}
impl<'a> Look<'a> {
    fn may(&self, n: Node) -> bool {
        let id = self.cx.g.id(n);
        debug_assert!(self.user == id || self.cx.g.is_cut(self.user, id) || self.cx.g.is_keyed(self.user, id) || self.cx.g.deps.of(self.user).contains(&id), "{:?} reads {n:?} without saying so", self.cx.g.node(self.user));
        !self.cx.g.is_cut(self.user, id) && !self.cx.g.is_keyed(self.user, id)
    }
    pub fn index(&self, object: &str) -> Option<u32> {
        self.cx.doc.objects.get_index_of(object).map(|i| i as u32)
    }
    pub fn obj(&self, i: u32) -> &'a Object {
        if self.may(Node::Obj(i)) { &self.st.objs[i as usize] } else { &self.cx.doc.objects[i as usize] }
    }
    /// An object for a driver: with its keys only, where two objects drive each other.
    fn for_driver(&self, i: u32) -> Cow<'a, Object> {
        if !self.cx.g.is_keyed(self.user, self.cx.g.id(Node::Obj(i))) {
            return Cow::Borrowed(self.obj(i));
        }
        let (name, base) = self.cx.doc.objects.get_index(i as usize).unwrap();
        let a = &base.animation;
        let frame = animate::held_frame(a.step, self.cx.doc.scene.frame_start, self.st.frame);
        let mut o = (**base).clone();
        animate::write_object(&mut o, animate::sample(self.cx.doc, a, frame, &|p: &str| props::get_numbers(self.cx.doc, Kind::Object, name, p).ok()));
        Cow::Owned(o)
    }
    pub fn xf(&self, i: u32) -> Affine3A {
        if self.may(Node::Xf(i)) { self.st.xf[i as usize] } else { Affine3A::from_mat4(self.cx.doc.objects[i as usize].matrix_basis()) }
    }
    pub fn geom(&self, i: u32) -> Option<&'a Arc<Geom>> {
        if self.may(Node::Geom(i)) { self.st.geom[i as usize].as_ref() } else { None }
    }
    pub fn copies(&self, i: u32) -> Option<&'a Arc<Copies>> {
        if self.may(Node::Copies(i)) { self.st.copies[i as usize].as_ref() } else { None }
    }
    fn curve(&self, object: &str) -> Option<&'a Arc<CurveData>> {
        let ObjectData::Curve(c) = &self.cx.doc.objects.get(object)?.data else { return None };
        let i = self.cx.doc.curves.get_index_of(c)?;
        self.may(Node::Curve(i as u32)).then(|| &self.st.curves[i])
    }
    /// Posed bones of an armature object, if bone `b` of it is ready.
    fn bones(&self, i: u32, b: usize) -> Option<(&'a Rig, &'a [Affine3A])> {
        let rig = self.cx.g.rigs[i as usize].as_deref()?;
        let node = self.cx.g.bone_node(i, b);
        if !self.may(node) {
            return None;
        }
        match node {
            Node::Unit(..) => Some((rig, self.st.raw.get(&i)?)),
            _ => Some((rig, self.st.pose[i as usize].as_deref()?)),
        }
    }
    /// What the parent does to an object: parent matrix, bone, and the matrix remembered at parenting.
    fn parent(&self, i: u32) -> Option<Affine3A> {
        // seen from this object's own matrix, whoever asks
        let me = self.as_place_of(i);
        me.parent_for(me.obj(i))
    }
    fn parent_for(&self, o: &Object) -> Option<Affine3A> {
        let me = self;
        let p = self.index(o.parent.as_deref()?)?;
        let mut m = me.xf(p);
        if let Some(bone) = &o.parent_bone {
            if let Some(b) = self.cx.g.rigs[p as usize].as_deref().and_then(|r| r.bone(bone)) {
                // hangs on the tail
                m = match me.bones(p, b) {
                    Some((rig, pose)) => m * pose[b] * Affine3A::from_translation(Vec3::Y * rig.bones[b].length),
                    None => {
                        let r = &self.cx.g.rigs[p as usize].as_deref()?.bones[b];
                        m * r.rest * Affine3A::from_translation(Vec3::Y * r.length)
                    }
                };
            }
        }
        Some(m * Affine3A::from_mat4(o.matrix_parent_inverse))
    }
    fn as_place_of(&self, i: u32) -> Look<'a> {
        Look { user: self.cx.g.id(Node::Xf(i)), ..*self }
    }
    fn frame_of(&self, i: u32) -> Frame {
        match self.parent(i) {
            Some(parent) => Frame::Object { parent, own_rotation: Quat::IDENTITY },
            None => Frame::Object { parent: Affine3A::IDENTITY, own_rotation: self.as_place_of(i).obj(i).rotation() },
        }
    }
    /// Space of object `t` -> space of object `i`, exact where they hang on each other.
    fn relative(&self, i: u32, t: u32) -> Affine3A {
        let own = |a: u32| {
            let o = self.as_place_of(a).obj(a);
            let plain = o.parent_bone.is_none() && !o.constraints.iter().any(|c| !c.mute && c.influence > 0.0) && !o.rigid_body.as_ref().is_some_and(|b| b.kind == RigidBodyKind::Active);
            (plain, o.parent.as_deref(), Affine3A::from_mat4(o.matrix_parent_inverse * o.matrix_basis()))
        };
        let (a, b) = (own(i), own(t));
        let name = |i: u32| Some(&*self.cx.g.names[i as usize]);
        if a.0 && a.1.is_some() && a.1 == name(t) {
            a.2.inverse()
        } else if b.0 && b.1.is_some() && b.1 == name(i) {
            b.2
        } else if a.0 && b.0 && a.1.is_some() && a.1 == b.1 {
            a.2.inverse() * b.2
        } else {
            self.xf(i).inverse() * self.xf(t)
        }
    }
}
impl Targets for Look<'_> {
    fn target(&self, object: &str, bone: &str, head_tail: f32) -> Option<(Affine3A, Frame)> {
        let i = self.index(object)?;
        let world = self.xf(i);
        if bone.is_empty() {
            return Some((world, self.frame_of(i)));
        }
        let rig = self.cx.g.rigs[i as usize].as_deref()?;
        let b = rig.bone(bone)?;
        Some(match self.bones(i, b) {
            Some((rig, pose)) => bone_target(rig, pose, world, b, head_tail),
            None => bone_target(rig, &rig.bones.iter().map(|b| b.rest).collect::<Vec<_>>(), world, b, head_tail),
        })
    }
    fn path(&self, object: &str) -> Option<Arc<Path>> {
        Some(self.curve(object)?.path())
    }
    fn nearest(&self, object: &str, local: Vec3) -> Option<(Vec3, Vec3)> {
        self.geom(self.index(object)?)?.bvh().nearest(local, f32::INFINITY).map(|h| (h.position, h.normal))
    }
}

/// Compute one node. Geometry and physics are not done here, see `evaluator.rs`.
pub(crate) fn compute(cx: Cx, st: &State, id: Id) -> (Out, Vec<String>) {
    let look = Look { cx, st, user: id };
    let mut bad = vec![];
    let doc = cx.doc;
    let node = cx.g.node(id);
    macro_rules! data {
        ($kind:ident, $map:ident, $i:expr, $have:expr, $write:expr) => {{
            let (name, base) = doc.$map.get_index($i as usize).unwrap();
            Out::$kind(animated(look, Kind::$kind, name, base, &base.animation, $have, |t, p| props::numbers_in(t, Kind::$kind, p), $write, &mut bad))
        }};
    }
    let out = match node {
        Node::Obj(i) => {
            let (name, base) = doc.objects.get_index(i as usize).unwrap();
            Out::Obj(animated(look, Kind::Object, name, base, &base.animation, &st.objs[i as usize], props::object_numbers, animate::write_object, &mut bad))
        }
        Node::Xf(i) => Out::Xf(world_matrix(look, i)),
        Node::Pose(i) => Out::Pose(pose(look, i)),
        Node::Unit(o, u) => {
            let rig = cx.g.rigs[o as usize].as_deref().unwrap();
            let mut p = st.raw.get(&o).cloned().unwrap_or_else(|| vec![Affine3A::IDENTITY; rig.bones.len()]);
            solve_unit(rig, u as usize, &cx.g.names[o as usize], look.obj(o), look.xf(o), &mut p, &look);
            Out::Unit(rig.units[u as usize].bones.iter().map(|b| (*b, p[*b as usize])).collect())
        }
        Node::Copies(i) => Out::Copies(copies(look, i, &[], &mut bad)),
        Node::Curve(i) => data!(Curve, curves, i, &st.curves[i as usize].curve, |t, s| props::apply(t, Kind::Curve, &s)),
        Node::Text(i) => data!(Text, texts, i, &st.texts[i as usize], |t, s| props::apply(t, Kind::Text, &s)),
        Node::Light(i) => data!(Light, lights, i, &st.lights[i as usize], |t, s| props::apply(t, Kind::Light, &s)),
        Node::Camera(i) => data!(Camera, cameras, i, &st.cameras[i as usize], |t, s| props::apply(t, Kind::Camera, &s)),
        Node::World(i) => data!(World, worlds, i, &st.worlds[i as usize], |t, s| animate::write_nodes(t, |w| &mut w.node_tree, Kind::World, s)),
        Node::Material(i) => {
            let (name, base) = doc.materials.get_index(i as usize).unwrap();
            Out::Material(material(look, i, name, base, &mut bad))
        }
        Node::Scene => {
            let base = &doc.scene;
            let mut s = animated(look, Kind::Scene, "", base, &base.animation, &st.scene, |t, p| props::numbers_in(t, Kind::Scene, p), |t, s| props::apply(t, Kind::Scene, &s), &mut bad);
            if s.frame_current != st.frame {
                Arc::make_mut(&mut s).frame_current = st.frame;
            }
            Out::Scene(if *s == *st.scene { st.scene.clone() } else { s })
        }
        Node::Rigid | Node::Action(_) | Node::Mesh(_) | Node::Image(_) | Node::Geom(_) => Out::Source,
    };
    (out, bad)
}

/// A datablock with its curves and drivers applied; the previous result when nothing changed.
#[allow(clippy::too_many_arguments)]
fn animated<T: Clone + PartialEq + 'static>(
    look: Look, kind: Kind, name: &str, base: &Arc<T>, a: &AnimData, have: &Arc<T>, read: impl Fn(&T, &str) -> Result<Vec<f32>>, write: impl Fn(&mut T, Vec<Set>) -> Vec<String>, bad: &mut Vec<String>,
) -> Arc<T> {
    let drivers = look.cx.g.drivers.get(&look.user);
    if !animate::is_timed(a) && drivers.is_none() {
        return base.clone();
    }
    let frame = animate::held_frame(a.step, look.cx.doc.scene.frame_start, look.st.frame);
    let mut t = (**base).clone();
    // the document knows bones and shape keys that are not stored because they are at rest
    let stored = |p: &str| props::get_numbers(look.cx.doc, kind, name, p).ok();
    let sets = animate::sample(look.cx.doc, a, frame, &stored);
    if !sets.is_empty() {
        bad.extend(write(&mut t, sets));
    }
    for d in drivers.into_iter().flat_map(|d| d.iter()) {
        let vars: Result<Vec<f64>> = d.expr.names.iter().map(|n| if n == "frame" { Ok(frame as f64) } else { variable(look, name, d, n, &t, &read) }).collect();
        let v = vars.map(|v| d.expr.eval(&v) as f32);
        match v {
            Ok(v) if v.is_finite() => bad.extend(write(&mut t, vec![Set { path: &d.driver.data_path, index: d.driver.array_index, value: v }])),
            Ok(_) => bad.push(format!("driver of `{}`: `{}` has no value at frame {frame}", d.driver.data_path, d.driver.expression)),
            Err(e) => bad.push(format!("driver of `{}`: {e}", d.driver.data_path)),
        }
    }
    if t == **have { have.clone() } else { Arc::new(t) }
}

/// Where the channels alone put a bone, before constraints.
fn keyed_bone(rig: &Rig, o: &Object, b: usize) -> Affine3A {
    let bone = &rig.bones[b];
    let parent = bone.parent.map(|p| keyed_bone(rig, o, p as usize));
    let basis = o.pose.bones.get(&bone.name).map_or(Affine3A::IDENTITY, |p| Affine3A::from_mat4(p.matrix_basis()));
    let fk = Fk::new(bone, parent.as_ref());
    let m = fk.pose_of(&basis);
    bone.cheat(&o.expressions).map_or(m, |c| fk.cheated(m, c))
}

/// The value of one driver variable. `own` is the datablock being driven, as far as it is done.
fn variable<T: 'static>(look: Look, own_name: &str, d: &Compiled, name: &str, own: &T, read: &impl Fn(&T, &str) -> Result<Vec<f32>>) -> Result<f64> {
    let v = d.driver.variables.iter().find(|v| v.name == *name).ok_or_else(|| Error::not_found("variable", name, d.driver.variables.iter().map(|v| &*v.name)))?;
    let st = look.st;
    let doc = look.cx.doc;
    let object = |n: &str| look.index(n).ok_or_else(|| Error::not_found("object", n, doc.objects.keys().map(|k| &**k)));
    // world matrix of an object or bone
    let me = |i: u32| (own as &dyn std::any::Any).downcast_ref::<Object>().filter(|_| look.user == look.cx.g.id(Node::Obj(i)));
    let place = |o: &str, b: &str| -> Result<Affine3A> {
        let i = object(o)?;
        if let Some(own) = me(i) {
            let world = look.parent_for(own).unwrap_or(Affine3A::IDENTITY) * Affine3A::from_mat4(own.matrix_basis());
            if b.is_empty() {
                return Ok(world);
            }
            if let Some((rig, b)) = look.cx.g.rigs[i as usize].as_deref().and_then(|r| Some((r, r.bone(b)?))) {
                return Ok(world * keyed_bone(rig, own, b));
            }
        }
        look.target(o, b, 0.0).map(|t| t.0).ok_or_else(|| Error::invalid(format!("\"{o}\" has no bone \"{b}\"")))
    };
    Ok(match v.kind {
        DriverVarKind::SingleProp => {
            let kind = if v.id_type.is_empty() { Kind::Object } else { Kind::parse(&v.id_type)? };
            let itself = v.id.is_empty() || v.id == own_name && look.cx.g.node(look.user).kind() == Some(kind);
            let numbers = if let (Kind::Object, Some(rest)) = (kind, v.data_path.strip_prefix("matrix_world")) {
                let m = place(if v.id.is_empty() { own_name } else { &v.id }, "")?;
                let i: Vec<usize> = rest.split(['[', ']']).filter_map(|s| s.parse().ok()).collect();
                let [r, c] = i[..] else { return Err(Error::invalid("read one number of a matrix like `matrix_world[0][3]` (row, column)")) };
                if r > 3 || c > 3 {
                    return Err(Error::invalid("matrix_world has 4 rows and 4 columns, counted from 0"));
                }
                vec![Mat4::from(m).row(r)[c]]
            } else if itself {
                read(own, &v.data_path)?
            } else {
                let i = || doc.names(kind).iter().position(|n| *n == v.id).ok_or_else(|| Error::not_found(kind.label(), &v.id, doc.names(kind)));
                let node = match kind {
                    Kind::Scene => Some(Node::Scene),
                    Kind::Material => Some(Node::Material(i()? as u32)),
                    Kind::World => Some(Node::World(i()? as u32)),
                    Kind::Light => Some(Node::Light(i()? as u32)),
                    Kind::Camera => Some(Node::Camera(i()? as u32)),
                    Kind::Curve => Some(Node::Curve(i()? as u32)),
                    Kind::Text => Some(Node::Text(i()? as u32)),
                    _ => None,
                };
                match kind {
                    _ if node.is_some_and(|n| !look.may(n)) => props::get_numbers(doc, kind, &v.id, &v.data_path)?,
                    Kind::Object => props::object_numbers(&look.for_driver(object(&v.id)?), &v.data_path)?,
                    Kind::Scene => props::numbers_in(&*st.scene, kind, &v.data_path)?,
                    Kind::Material => props::numbers_in(&*st.materials[i()?], kind, &v.data_path)?,
                    Kind::World => props::numbers_in(&*st.worlds[i()?], kind, &v.data_path)?,
                    Kind::Light => props::numbers_in(&*st.lights[i()?], kind, &v.data_path)?,
                    Kind::Camera => props::numbers_in(&*st.cameras[i()?], kind, &v.data_path)?,
                    Kind::Curve => props::numbers_in(&*st.curves[i()?].curve, kind, &v.data_path)?,
                    Kind::Text => props::numbers_in(&*st.texts[i()?], kind, &v.data_path)?,
                    k => props::get_numbers(doc, k, &v.id, &v.data_path)?,
                }
            };
            numbers[0] as f64
        }
        DriverVarKind::LocDiff => {
            let (a, b) = (place(&v.id, &v.bone)?, place(&v.id2, &v.bone2)?);
            (a.translation - b.translation).length() as f64
        }
        DriverVarKind::RotationDiff => {
            let (a, b) = (split(&place(&v.id, &v.bone)?).1, split(&place(&v.id2, &v.bone2)?).1);
            a.angle_between(b).min(std::f32::consts::TAU - a.angle_between(b)) as f64
        }
        DriverVarKind::Transforms => {
            let i = object(&v.id)?;
            let world = v.space == Space::World;
            // in the world only the rotation mode is needed, which nothing animates
            let o = me(i).map(Cow::Borrowed).unwrap_or_else(|| if world { Cow::Borrowed(&*doc.objects[i as usize]) } else { look.for_driver(i) });
            let bone = (!v.bone.is_empty()).then(|| o.pose.bones.get(&v.bone).cloned().unwrap_or_default());
            let (order, near) = bone.as_ref().map_or((o.rotation_mode, o.rotation_euler), |b| (b.rotation_mode, b.rotation_euler));
            let order = if matches!(order, RotationMode::Quaternion | RotationMode::AxisAngle) { RotationMode::Xyz } else { order };
            let (loc, rot, scale, volume) = if world {
                let m = place(&v.id, &v.bone)?;
                (m.translation.into(), constraints::matrix_euler(&m.matrix3, order, near), split(&m).2, m.matrix3.determinant())
            } else if let Some(b) = &bone {
                let held = look.cx.g.rigs[i as usize].as_deref().is_some_and(|r| r.bone(&v.bone).is_some_and(|b| r.bones[b].connected));
                (if held { Vec3::ZERO } else { b.location }, constraints::small_euler(b.rotation(), order), b.scale, b.scale.element_product())
            } else {
                (o.location, constraints::small_euler(o.rotation(), order), o.scale, o.scale.element_product())
            };
            let t = v.transform_type.to_uppercase();
            let axis = match t.as_bytes().last() {
                Some(b'X') => 0,
                Some(b'Y') => 1,
                _ => 2,
            };
            match t.split('_').next().unwrap_or("") {
                "LOC" => loc[axis] as f64,
                "ROT" => rot[axis] as f64,
                "SCALE" if t == "SCALE_AVG" => volume.abs().cbrt() as f64,
                "SCALE" => scale[axis] as f64,
                _ => return Err(Error::not_found("transform_type", &v.transform_type, ["LOC_X", "LOC_Y", "LOC_Z", "ROT_X", "ROT_Y", "ROT_Z", "SCALE_X", "SCALE_Y", "SCALE_Z", "SCALE_AVG"])),
            }
        }
    })
}

fn material(look: Look, i: u32, name: &str, base: &Arc<Material>, bad: &mut Vec<String>) -> Arc<Material> {
    let have = &look.st.materials[i as usize];
    let write = |t: &mut Material, s: Vec<Set>| animate::write_nodes(t, |m| &mut m.node_tree, Kind::Material, s);
    let binds = look.cx.g.material_binds.get(&i);
    let m = animated(look, Kind::Material, name, base, &base.animation, have, |t, p| props::numbers_in(t, Kind::Material, p), write, bad);
    let Some(binds) = binds else { return m };
    // characters change colours with their expression
    let mut changed = (*m).clone();
    let mut any = false;
    for b in binds {
        let Some(e) = armature_of(look, b.armature).and_then(|a| a.expressions.get_full(&b.expression)) else { continue };
        let w = expression_weights(armature_of(look, b.armature).unwrap(), &look.obj(b.armature).expressions)[e.0];
        let Some(bind) = e.2.materials.get(b.index).filter(|_| w > 0.0) else { continue };
        match props::numbers_in(&*m, Kind::Material, &bind.path) {
            Ok(rest) => {
                let now = props::numbers_in(&changed, Kind::Material, &bind.path).unwrap_or(rest.clone());
                let sets = bind.value.iter().zip(rest.iter().zip(&now)).enumerate().map(|(i, (to, (r, n)))| Set { path: &bind.path, index: i as u32, value: n + (to - r) * w }).collect();
                bad.extend(write(&mut changed, sets));
                any = true;
            }
            Err(e) => bad.push(format!("expression \"{}\": {e}", b.expression)),
        }
    }
    if !any {
        m
    } else if changed == **have {
        have.clone()
    } else {
        Arc::new(changed)
    }
}
fn armature_of<'a>(look: Look<'a>, object: u32) -> Option<&'a Armature> {
    look.cx.g.rigs[object as usize].as_deref().map(|r| &*r.armature)
}

/// How strongly every expression shows, after the rules by which one can switch off others.
pub(crate) fn expression_weights(a: &Armature, values: &IndexMap<String, f32>) -> Vec<f32> {
    let raw: Vec<f32> = a
        .expressions
        .iter()
        .map(|(n, e)| {
            let v = values.get(n).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            if e.is_binary { (v > 0.5) as u32 as f32 } else { v }
        })
        .collect();
    let group = |n: &str| match n {
        "blink" | "blinkLeft" | "blinkRight" => 1,
        "lookUp" | "lookDown" | "lookLeft" | "lookRight" => 2,
        "aa" | "ih" | "ou" | "ee" | "oh" => 3,
        _ => 0,
    };
    // what is left of blinks, looks and mouth shapes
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

fn world_matrix(look: Look, i: u32) -> Affine3A {
    let o = look.obj(i);
    if !look.st.no_bodies && o.rigid_body.as_ref().is_some_and(|b| b.kind == RigidBodyKind::Active) {
        if let Some(m) = look.st.bodies.get(&look.cx.g.names[i as usize]) {
            return *m;
        }
    }
    let basis = Affine3A::from_mat4(o.matrix_basis());
    let frame = look.frame_of(i);
    let world = match frame {
        Frame::Object { parent, .. } if o.parent.is_some() => parent * basis,
        _ => basis,
    };
    if !world.is_finite() {
        return Affine3A::IDENTITY;
    }
    if o.constraints.is_empty() { world } else { constraints::run(&o.constraints, world, &frame, o.rotation_mode, 0.0, &look) }
}

/// All bones of an armature, before springs.
pub(crate) fn pose(look: Look, i: u32) -> Arc<[Affine3A]> {
    let Some(rig) = look.cx.g.rigs[i as usize].as_deref() else { return Arc::new([]) };
    if look.cx.g.is_split(i) {
        return look.st.raw.get(&i).map_or_else(|| rig.bones.iter().map(|b| b.rest).collect(), |r| r.as_slice().into());
    }
    let mut p: Vec<Affine3A> = rig.bones.iter().map(|b| b.rest).collect();
    // only bone constraints care where the armature stands
    let o = look.obj(i);
    let world = if rig.needs_world { look.xf(i) } else { Affine3A::IDENTITY };
    for u in 0..rig.units.len() {
        solve_unit(rig, u, &look.cx.g.names[i as usize], o, world, &mut p, &look);
    }
    p.into()
}

/// What the shape of object `i` depends on. `None`: it has none.
pub(crate) fn recipe(look: Look, i: u32) -> Option<Recipe> {
    let doc = look.cx.doc;
    let st = look.st;
    if !doc.objects[i as usize].data.is_geometry() {
        return None;
    }
    let o = look.obj(i);
    let curve = |n: &Option<String>| look.curve(n.as_deref()?).map(|c| c.curve.clone());
    let mut shapes = vec![];
    let source = match &o.data {
        ObjectData::Mesh(m) => {
            let m = doc.meshes.get(m)?;
            shapes = shape_values(look, i, o, m);
            Source::Mesh(m.clone())
        }
        ObjectData::Curve(c) => {
            let c = doc.curves.get_index_of(c)?;
            let c = if look.may(Node::Curve(c as u32)) { &st.curves[c].curve } else { &doc.curves[c] };
            let scale = c.bevel_object.as_deref().and_then(|n| look.index(n)).map_or(Vec3::ONE, |i| look.obj(i).scale);
            Source::Curve(c.clone(), curve(&c.bevel_object).map(|b| (b, scale)), curve(&c.taper_object))
        }
        ObjectData::Font(t) => {
            let t = doc.texts.get_index_of(t)?;
            Source::Text(if look.may(Node::Text(t as u32)) { &st.texts[t] } else { &doc.texts[t] }.clone())
        }
        _ => return None,
    };
    let render = st.quality == Quality::Render;
    let modifiers: Vec<Modifier> = o.modifiers.iter().filter(|m| if render { m.show_render } else { m.show_viewport }).cloned().collect();
    let mut r = Recipe { source, shapes, render: render && !modifiers.is_empty(), frame: None, fps: 0.0, world: Affine3A::IDENTITY, inputs: vec![], images: vec![], collections: vec![], modifiers: vec![] };
    for m in &modifiers {
        if m.kind.is_time_dependent() {
            r.frame = Some(st.frame);
            r.fps = doc.scene.fps;
        }
        for t in m.kind.object_refs() {
            let Some(k) = look.index(t).filter(|_| !r.inputs.iter().any(|x| x.name == *t)) else { continue };
            let mut input = Input { name: t.into(), place: look.relative(i, k), ..Default::default() };
            match &m.kind {
                ModifierKind::Armature { .. } => input.pose = look.cx.g.rigs[k as usize].clone().and_then(|r| Some((r, if look.may(Node::Pose(k)) { st.pose[k as usize].clone()? } else { return None }))),
                ModifierKind::Mirror { .. } | ModifierKind::SimpleDeform { .. } => {}
                ModifierKind::Curve { .. } => input.curve = look.curve(t).map(|c| c.curve.clone()),
                ModifierKind::Array { curve: Some(c), .. } if c == t => input.curve = look.curve(t).map(|c| c.curve.clone()),
                ModifierKind::Array { .. } => {}
                ModifierKind::Scatter { .. } => input.mesh = look.geom(k).map(|g| g.mesh.clone()),
                _ => input.mesh = look.geom(k).map(|g| g.mesh.clone()),
            }
            r.inputs.push(input);
        }
        match &m.kind {
            ModifierKind::Displace { texture: Texture { image: Some(n), .. }, .. } => r.images.extend(doc.images.get(n).map(|i| (n.clone(), i.clone()))),
            ModifierKind::Scatter { collection, .. } => {
                // "up" and "per square metre" are meant in the world
                let mut w = look.xf(i);
                w.translation = Vec3A::ZERO;
                r.world = w;
                r.collections.extend(collection.iter().map(|c| (c.clone(), doc.collection_objects(c))));
            }
            _ => {}
        }
    }
    r.modifiers = modifiers;
    Some(r)
}

/// (key, value) of the shape keys that show, from the object's own values and from expressions.
fn shape_values(look: Look, i: u32, o: &Object, m: &Mesh) -> Vec<(u32, f32)> {
    let mut v: IndexMap<u32, f32> = IndexMap::new();
    let find = |n: &str| m.shape_keys.iter().position(|k| k.name == n).filter(|k| *k > 0).map(|k| k as u32);
    for (n, x) in o.shape_keys.iter().filter(|(_, x)| **x != 0.0) {
        if let Some(k) = find(n) {
            v.insert(k, *x);
        }
    }
    let mut weights: Option<(u32, Vec<f32>)> = None;
    for b in look.cx.g.shape_binds.get(&i).into_iter().flatten() {
        let Some(a) = armature_of(look, b.armature) else { continue };
        if weights.as_ref().is_none_or(|w| w.0 != b.armature) {
            weights = Some((b.armature, expression_weights(a, &look.obj(b.armature).expressions)));
        }
        let Some((e, _, ex)) = a.expressions.get_full(&b.expression) else { continue };
        let w = weights.as_ref().unwrap().1[e];
        if let Some((s, k)) = ex.shape_keys.get(b.index).filter(|_| w > 0.0).and_then(|s| Some((s, find(&s.shape_key)?))) {
            *v.entry(k).or_insert(0.0) += w * s.weight;
        }
    }
    v.retain(|_, x| *x != 0.0 && x.is_finite());
    v.sort_unstable_keys();
    v.into_iter().collect()
}
